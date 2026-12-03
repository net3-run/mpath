//! Synchronized TCP simultaneous-open hole-punching strategy.

use std::time::{Duration, Instant};

use hio::{Either, select};
use mpath_ctl::NS_PUNCH_TCP;
use mpath_link::{AsyncLink, LinkAddr, LinkKind, OwnedBuf};

use crate::{
  Error, PunchContext, PunchHost, PunchMethod, PunchPacket, PunchProbeKind, PunchSignal,
  PunchStrategy, PunchedPath, Result,
  coord::{BoundedAddrList, add_instant, is_usable_addr},
  push_unique_addr, recv_ctl_decode, same_ip_family, send_ctl_encode,
};

/// Initiator TCP simultaneous-open sync (`0x0400`).
pub const MSG_TCP_SYN: u16 = 0x0400;
/// Responder TCP simultaneous-open go signal (`0x0401`).
pub const MSG_TCP_GO: u16 = 0x0401;

const MAX_TCP_ADDR: usize = 8;
/// Per-attempt cap mirroring EasyTier's 3 s simultaneous-open connect window.
const TCP_CONNECT_TIMEOUT_MAX: Duration = Duration::from_secs(3);
/// Lower bound of the randomised micro-backoff between connect attempts.
const TCP_BACKOFF_MIN_MS: u64 = 10;
/// Upper bound of the randomised micro-backoff between connect attempts.
const TCP_BACKOFF_MAX_MS: u64 = 100;
/// Budget for draining the peer's trailing `Pong` after our simultaneous open.
const TCP_PONG_DRAIN: Duration = Duration::from_millis(30);

type TcpSync = BoundedAddrList<MAX_TCP_ADDR>;

/// Synchronized TCP simultaneous-open puncher reusing the connected TCP link.
#[derive(Clone, Copy, Debug)]
pub struct TcpPuncher {
  pub retry_cnt: usize,
  pub verify_timeout: Duration,
}

impl Default for TcpPuncher {
  fn default() -> Self {
    Self {
      retry_cnt: 3,
      verify_timeout: Duration::from_millis(800),
    }
  }
}

impl TcpPuncher {
  #[must_use]
  pub const fn method(&self) -> PunchMethod {
    PunchMethod::TcpSimOpen
  }

  #[must_use]
  pub const fn signal_range(&self) -> (u16, u16) {
    (*NS_PUNCH_TCP.start(), *NS_PUNCH_TCP.end())
  }

  fn pick_local_bind<H, S>(&self, ctx: &PunchContext<'_, H, S>) -> LinkAddr
  where
    H: PunchHost,
    S: PunchSignal,
  {
    if let Some(cand) = ctx
      .local
      .candidate_li
      .iter()
      .find(|c| !c.reflexive && c.addr.kind.is_tcp() && c.addr.port_hint != 0)
    {
      return cand.addr;
    }
    let is_v6 = ctx
      .remote
      .candidate_li
      .iter()
      .any(|c| matches!(c.addr.kind, LinkKind::TcpV6 | LinkKind::UdpV6));
    let mut addr = LinkAddr::unspec(if is_v6 {
      LinkKind::TcpV6
    } else {
      LinkKind::TcpV4
    });
    addr.port_hint = fastrand::u16(35000..=55000);
    addr
  }

  fn advertised_tcp_li<H, S>(
    &self,
    ctx: &PunchContext<'_, H, S>,
    local_bind: LinkAddr,
  ) -> Vec<LinkAddr>
  where
    H: PunchHost,
    S: PunchSignal,
  {
    let mut li: Vec<LinkAddr> = ctx
      .local
      .candidate_li
      .iter()
      .filter(|c| c.addr.kind.is_tcp() && c.addr.port_hint != 0)
      .map(|c| c.addr)
      .collect();
    if li.is_empty() && local_bind.port_hint != 0 {
      // Carry forward known public IP from matching-family UDP/STUN candidate paired with TCP bind port.
      for cand in &ctx.local.candidate_li {
        if cand.reflexive && cand.addr.kind.is_socket() && same_ip_family(cand.addr, local_bind) {
          let mut derived = normalize_tcp_kind(cand.addr);
          derived.port_hint = local_bind.port_hint;
          push_unique_addr(&mut li, derived);
        }
      }
      push_unique_addr(&mut li, local_bind);
    }
    li
  }

  fn collect_remote_tcp_li<H, S>(
    &self,
    ctx: &PunchContext<'_, H, S>,
    local_bind: LinkAddr,
    sync_li: &[LinkAddr],
  ) -> Vec<LinkAddr>
  where
    H: PunchHost,
    S: PunchSignal,
  {
    let mut li = Vec::new();
    for &addr in sync_li {
      let norm = normalize_tcp_kind(addr);
      if is_usable_addr(&norm) && same_ip_family(local_bind, norm) {
        push_unique_addr(&mut li, norm);
      }
    }
    for cand in &ctx.remote.candidate_li {
      if cand.addr.kind.is_tcp()
        && is_usable_addr(&cand.addr)
        && same_ip_family(local_bind, cand.addr)
      {
        push_unique_addr(&mut li, cand.addr);
      }
    }
    li
  }

  async fn send_pong<H, S>(
    ctx: &PunchContext<'_, H, S>,
    link: &H::Link,
    src: &LinkAddr,
    pkt: &PunchPacket,
    mut pong_buf: H::Buf,
  ) -> H::Buf
  where
    H: PunchHost,
    S: PunchSignal,
  {
    if ctx
      .fill_probe_buf(&mut pong_buf, &pkt.pong(ctx.local.nonce))
      .is_ok()
    {
      let (_, returned) = link.send_to(src, pong_buf).await;
      pong_buf = returned;
    }
    pong_buf
  }

  /// Connects to one candidate and confirms the session token with a
  /// `Ping`/`Pong` exchange, answering a peer `Ping` so both simultaneous-open
  /// directions are verified.
  async fn verify_link<H, S>(
    &self,
    ctx: &PunchContext<'_, H, S>,
    link: H::Link,
    remote: LinkAddr,
    start: Instant,
    deadline: Instant,
  ) -> Result<PunchedPath<H::Link>>
  where
    H: PunchHost,
    S: PunchSignal,
  {
    let ping = PunchPacket::ping(ctx.session_token, ctx.local.nonce, 1);
    let mut buf = ctx.host.alloc_buf();
    if let Err(err) = ctx.fill_probe_buf(&mut buf, &ping) {
      ctx.host.recycle_buf(buf);
      return Err(err);
    }
    let (res, buf) = link.send_to(&remote, buf).await;
    if let Err(err) = res {
      ctx.host.recycle_buf(buf);
      return Err(Error::Link(err));
    }

    let wait = self
      .verify_timeout
      .min(deadline.saturating_duration_since(ctx.host.now()));
    match select(link.recv_from(buf), ctx.host.sleep(wait)).await {
      Either::Left((Ok((len, src)), rbuf)) => {
        let Some(pkt) = rbuf
          .as_slice()
          .get(..len)
          .and_then(|s| ctx.match_probe(s, None))
          .filter(|pkt| pkt.sender_nonce != ctx.local.nonce)
        else {
          ctx.host.recycle_buf(rbuf);
          return Err(Error::PacketMagic);
        };
        let mut rbuf_opt = Some(rbuf);
        // A peer `Ping` is answered to prove the reverse direction opened too, then we
        // drain until the peer's `Pong` arrives or `TCP_PONG_DRAIN` expires.
        if pkt.kind == PunchProbeKind::Ping {
          let mut pong_buf = ctx.host.alloc_buf();
          pong_buf = Self::send_pong(ctx, &link, &src, &pkt, pong_buf).await;
          let drain_until = add_instant(ctx.host.now(), TCP_PONG_DRAIN);
          while let Some(drain_buf) = rbuf_opt.take() {
            let now = ctx.host.now();
            if now >= drain_until {
              rbuf_opt = Some(drain_buf);
              break;
            }
            let remain = drain_until.saturating_duration_since(now);
            match select(link.recv_from(drain_buf), ctx.host.sleep(remain)).await {
              Either::Left((Ok((dlen, dsrc)), next_buf)) => {
                let dpkt = next_buf
                  .as_slice()
                  .get(..dlen)
                  .and_then(|s| ctx.match_probe(s, None))
                  .filter(|p| p.sender_nonce != ctx.local.nonce);
                rbuf_opt = Some(next_buf);
                let Some(dpkt) = dpkt else {
                  continue;
                };
                match dpkt.kind {
                  PunchProbeKind::Ping => {
                    pong_buf = Self::send_pong(ctx, &link, &dsrc, &dpkt, pong_buf).await;
                  }
                  PunchProbeKind::Pong => break,
                }
              }
              Either::Left((Err(err), next_buf)) => {
                ctx.host.recycle_buf(next_buf);
                ctx.host.recycle_buf(pong_buf);
                return Err(Error::Link(err));
              }
              Either::Right(()) => break,
            }
          }
          ctx.host.recycle_buf(pong_buf);
        }
        if let Some(rbuf) = rbuf_opt {
          ctx.host.recycle_buf(rbuf);
        }
        let rtt = ctx.host.now().saturating_duration_since(start);
        Ok(PunchedPath { link, remote, rtt })
      }
      Either::Left((Err(err), rbuf)) => {
        ctx.host.recycle_buf(rbuf);
        Err(Error::Link(err))
      }
      Either::Right(()) => Err(Error::Timeout),
    }
  }

  async fn connect_and_verify<H, S>(
    &self,
    ctx: &PunchContext<'_, H, S>,
    local_bind: LinkAddr,
    remote_li: &[LinkAddr],
  ) -> Result<Vec<PunchedPath<H::Link>>>
  where
    H: PunchHost,
    S: PunchSignal,
  {
    if remote_li.is_empty() {
      return Err(Error::NoCandidate);
    }
    let start = ctx.host.now();
    let deadline = add_instant(start, ctx.timeout);
    let mut attempt = 0usize;

    loop {
      let now = ctx.host.now();
      if now >= deadline {
        return Err(Error::Timeout);
      }
      let target = remote_li[attempt % remote_li.len()];
      let budget = TCP_CONNECT_TIMEOUT_MAX.min(deadline.saturating_duration_since(now));
      if let Ok(link) = ctx.host.tcp_sim_open(&local_bind, &target, budget).await
        && let Ok(path) = self.verify_link(ctx, link, target, start, deadline).await
      {
        return Ok(vec![path]);
      }

      attempt = attempt.wrapping_add(1);
      if self.retry_cnt != 0 && attempt >= self.retry_cnt {
        return Err(Error::Timeout);
      }
      // EasyTier randomises the retry gap so two peers do not retry in lockstep.
      let jitter = Duration::from_millis(fastrand::u64(TCP_BACKOFF_MIN_MS..=TCP_BACKOFF_MAX_MS));
      let wait = jitter.min(deadline.saturating_duration_since(ctx.host.now()));
      if wait.is_zero() {
        return Err(Error::Timeout);
      }
      ctx.host.sleep(wait).await;
    }
  }
}

const fn normalize_tcp_kind(mut addr: LinkAddr) -> LinkAddr {
  addr.kind = match addr.kind {
    LinkKind::UdpV6 | LinkKind::TcpV6 => LinkKind::TcpV6,
    _ => LinkKind::TcpV4,
  };
  addr
}

impl<H: PunchHost> PunchStrategy<H> for TcpPuncher {
  fn method(&self) -> PunchMethod {
    PunchMethod::TcpSimOpen
  }

  fn signal_range(&self) -> (u16, u16) {
    (*NS_PUNCH_TCP.start(), *NS_PUNCH_TCP.end())
  }

  async fn initiate<S: PunchSignal>(
    &self,
    ctx: &PunchContext<'_, H, S>,
  ) -> Result<Vec<PunchedPath<H::Link>>> {
    let local_bind = self.pick_local_bind(ctx);
    let adv_li = self.advertised_tcp_li(ctx, local_bind);
    send_ctl_encode(
      ctx,
      MSG_TCP_SYN,
      1,
      &BoundedAddrList::<MAX_TCP_ADDR>(adv_li),
    )
    .await?;
    let (_, sync): (_, TcpSync) = recv_ctl_decode(ctx, MSG_TCP_GO).await?;
    let remote_li = self.collect_remote_tcp_li(ctx, local_bind, &sync.0);
    self.connect_and_verify(ctx, local_bind, &remote_li).await
  }

  async fn respond<S: PunchSignal>(
    &self,
    ctx: &PunchContext<'_, H, S>,
  ) -> Result<Vec<PunchedPath<H::Link>>> {
    let (req_id, sync): (_, TcpSync) = recv_ctl_decode(ctx, MSG_TCP_SYN).await?;
    let local_bind = self.pick_local_bind(ctx);
    let adv_li = self.advertised_tcp_li(ctx, local_bind);
    send_ctl_encode(
      ctx,
      MSG_TCP_GO,
      req_id,
      &BoundedAddrList::<MAX_TCP_ADDR>(adv_li),
    )
    .await?;
    let remote_li = self.collect_remote_tcp_li(ctx, local_bind, &sync.0);
    self.connect_and_verify(ctx, local_bind, &remote_li).await
  }
}
