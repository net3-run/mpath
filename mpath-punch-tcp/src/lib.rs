#![cfg_attr(docsrs, feature(doc_cfg))]

//! Synchronized TCP simultaneous-open hole-punching strategy.

use std::time::Duration;

use mpath_codec::{
  Decode, Encode, Reader, Result as CodecResult, Writer, decode_vec_bounded, encode_slice,
};
use mpath_ctl::NS_PUNCH_TCP;
use mpath_link::{AsyncLink, LinkAddr, LinkKind, OwnedBuf};
use mpath_punch::{
  Either, Error, PunchContext, PunchHost, PunchMethod, PunchPacket, PunchSignal, PunchStrategy,
  PunchedPath, Result, push_unique_addr, recv_ctl_decode, select2, send_ctl_encode,
};

/// Initiator TCP simultaneous-open sync (`0x0400`).
pub const MSG_TCP_SYN: u16 = 0x0400;
/// Responder TCP simultaneous-open go signal (`0x0401`).
pub const MSG_TCP_GO: u16 = 0x0401;

const MAX_TCP_ADDR: usize = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
struct TcpSync {
  addr_li: Vec<LinkAddr>,
}

impl Encode for TcpSync {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    let cnt = self.addr_li.len().min(MAX_TCP_ADDR);
    encode_slice(w, &self.addr_li[..cnt], MAX_TCP_ADDR)
  }
}

impl<'de> Decode<'de> for TcpSync {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      addr_li: decode_vec_bounded(r, MAX_TCP_ADDR)?,
    })
  }
}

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
      .find(|c| !c.reflexive && c.addr.kind.is_tcp())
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
      .filter(|c| c.addr.kind.is_tcp())
      .map(|c| c.addr)
      .collect();
    if li.is_empty() {
      // Carry forward known public IP from UDP/STUN candidate paired with TCP bind port.
      for cand in &ctx.local.candidate_li {
        if cand.reflexive {
          let mut derived = cand.addr;
          derived.kind = local_bind.kind;
          derived.port_hint = local_bind.port_hint;
          push_unique_addr(&mut li, derived);
        }
      }
      if local_bind.port_hint != 0 {
        push_unique_addr(&mut li, local_bind);
      }
    }
    li
  }

  fn collect_remote_tcp_li<H, S>(
    &self,
    ctx: &PunchContext<'_, H, S>,
    sync_li: &[LinkAddr],
  ) -> Vec<LinkAddr>
  where
    H: PunchHost,
    S: PunchSignal,
  {
    let mut li = Vec::new();
    for &addr in sync_li {
      push_unique_addr(&mut li, normalize_tcp_kind(addr));
    }
    for cand in &ctx.remote.candidate_li {
      if cand.addr.kind.is_tcp() {
        push_unique_addr(&mut li, cand.addr);
      }
    }
    li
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
    let per_try = ctx.timeout / u32::try_from(self.retry_cnt.max(1)).unwrap_or(1);

    let mut connected: Option<(H::Link, LinkAddr)> = None;
    for attempt in 0..self.retry_cnt.max(1) {
      let target = remote_li[attempt % remote_li.len()];
      if let Ok(link) = ctx.host.tcp_sim_open(&local_bind, &target, per_try).await {
        connected = Some((link, target));
        break;
      }
      ctx.host.sleep(Duration::from_millis(20)).await;
    }

    let Some((link, remote)) = connected else {
      return Err(Error::Timeout);
    };

    // Exchange 32-byte PunchPacket over TCP stream to verify session token match.
    let ping = PunchPacket::ping(ctx.session_token, ctx.local.nonce, 1);
    let mut buf = ctx.host.alloc_buf();
    ctx.fill_probe_buf(&mut buf, &ping)?;
    let (res, rx_buf) = link.send_to(&remote, buf).await;
    if let Err(err) = res {
      ctx.host.recycle_buf(rx_buf);
      return Err(Error::Link(err));
    }

    match select2(link.recv_from(rx_buf), ctx.host.sleep(self.verify_timeout)).await {
      Either::Left((Ok((len, _)), rbuf)) => {
        let matched = ctx.match_probe(&rbuf.as_slice()[..len], None).is_some();
        ctx.host.recycle_buf(rbuf);
        if matched {
          let rtt = ctx.host.now().saturating_duration_since(start);
          return Ok(vec![PunchedPath { link, remote, rtt }]);
        }
        Err(Error::PacketMagic)
      }
      Either::Left((Err(err), rbuf)) => {
        ctx.host.recycle_buf(rbuf);
        Err(Error::Link(err))
      }
      Either::Right(()) => Err(Error::Timeout),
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
    send_ctl_encode(ctx, MSG_TCP_SYN, 1, &TcpSync { addr_li: adv_li }).await?;
    let (_, sync): (_, TcpSync) = recv_ctl_decode(ctx, MSG_TCP_GO).await?;
    let remote_li = self.collect_remote_tcp_li(ctx, &sync.addr_li);
    self.connect_and_verify(ctx, local_bind, &remote_li).await
  }

  async fn respond<S: PunchSignal>(
    &self,
    ctx: &PunchContext<'_, H, S>,
  ) -> Result<Vec<PunchedPath<H::Link>>> {
    let (req_id, sync): (_, TcpSync) = recv_ctl_decode(ctx, MSG_TCP_SYN).await?;
    let local_bind = self.pick_local_bind(ctx);
    let adv_li = self.advertised_tcp_li(ctx, local_bind);
    send_ctl_encode(ctx, MSG_TCP_GO, req_id, &TcpSync { addr_li: adv_li }).await?;
    let remote_li = self.collect_remote_tcp_li(ctx, &sync.addr_li);
    self.connect_and_verify(ctx, local_bind, &remote_li).await
  }
}
