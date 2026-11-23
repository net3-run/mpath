#![cfg_attr(docsrs, feature(doc_cfg))]

//! Multi-port concurrent UDP hole-punching strategy for Open / Cone NAT pairs.

use std::time::Duration;

use mpath_codec::{
  Decode, Encode, Reader, Result as CodecResult, Writer, decode_vec_bounded, encode_slice,
};
use mpath_ctl::NS_PUNCH_CONE;
use mpath_link::LinkAddr;
use mpath_punch::{
  PunchContext, PunchHost, PunchMethod, PunchSignal, PunchStrategy, PunchedPath, Result,
  UdpProbeCfg, probe_udp_links, push_unique_addr, recv_ctl_decode, send_ctl_encode,
};

/// Initiator cone synchronization message (`0x0200`).
pub const MSG_CONE_SYN: u16 = 0x0200;
/// Responder cone synchronization message (`0x0201`).
pub const MSG_CONE_ACK: u16 = 0x0201;

const MAX_SYNC_ADDR: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
struct ConeAddrList(Vec<LinkAddr>);

impl Encode for ConeAddrList {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    let cnt = self.0.len().min(MAX_SYNC_ADDR);
    encode_slice(w, &self.0[..cnt], MAX_SYNC_ADDR)
  }
}

impl<'de> Decode<'de> for ConeAddrList {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self(decode_vec_bounded(r, MAX_SYNC_ADDR)?))
  }
}

/// Multi-port concurrent UDP Cone hole puncher (zero-fd handoff).
#[derive(Clone, Copy, Debug)]
pub struct ConePuncher {
  pub port_cnt: usize,
  pub burst_interval: Duration,
  pub partial_grace: Duration,
}

impl Default for ConePuncher {
  fn default() -> Self {
    Self {
      port_cnt: 4,
      burst_interval: Duration::from_millis(25),
      partial_grace: Duration::from_millis(150),
    }
  }
}

impl ConePuncher {
  #[must_use]
  pub const fn method(&self) -> PunchMethod {
    PunchMethod::Cone
  }

  #[must_use]
  pub const fn signal_range(&self) -> (u16, u16) {
    (*NS_PUNCH_CONE.start(), *NS_PUNCH_CONE.end())
  }

  async fn bind_and_collect<H, S>(
    &self,
    ctx: &PunchContext<'_, H, S>,
  ) -> Result<(Vec<H::Link>, Vec<LinkAddr>)>
  where
    H: PunchHost,
    S: PunchSignal,
  {
    let wanted = self.port_cnt.max(1);
    let mut link_li = Vec::with_capacity(wanted);

    // Prefer caller-provided local UDP bind endpoints first so STUN-discovered ports stay valid.
    for cand in &ctx.local.candidate_li {
      if link_li.len() >= wanted {
        break;
      }
      if !cand.reflexive
        && cand.addr.kind.is_udp()
        && let Ok(link) = ctx.host.bind_udp(&cand.addr).await
      {
        link_li.push(link);
      }
    }

    if link_li.len() < wanted {
      let rem = wanted - link_li.len();
      let extra = ctx.host.bind_udp_pool(&ctx.default_udp_bind(), rem).await?;
      link_li.extend(extra);
    }

    let adv_li = ctx.collect_local_udp_addr_li(&link_li, true, usize::MAX);
    Ok((link_li, adv_li))
  }

  fn collect_dst_li<H, S>(
    &self,
    ctx: &PunchContext<'_, H, S>,
    sync_li: &[LinkAddr],
  ) -> Vec<LinkAddr>
  where
    H: PunchHost,
    S: PunchSignal,
  {
    let mut dst_li = Vec::new();
    for &addr in sync_li {
      if addr.kind.is_udp()
        && addr.port_hint != 0
        && !addr
          .to_socket_addr()
          .is_ok_and(|sa| sa.ip().is_unspecified())
      {
        push_unique_addr(&mut dst_li, addr);
      }
    }
    for cand in &ctx.remote.candidate_li {
      if cand.addr.kind.is_udp()
        && cand.addr.port_hint != 0
        && !cand
          .addr
          .to_socket_addr()
          .is_ok_and(|sa| sa.ip().is_unspecified())
      {
        push_unique_addr(&mut dst_li, cand.addr);
      }
    }
    if dst_li.is_empty() {
      for &addr in sync_li {
        if addr.kind.is_udp() {
          push_unique_addr(&mut dst_li, addr);
        }
      }
    }
    dst_li
  }

  async fn run_probe<H, S>(
    &self,
    ctx: &PunchContext<'_, H, S>,
    mut link_li: Vec<H::Link>,
    remote_sync_li: &[LinkAddr],
  ) -> Result<Vec<PunchedPath<H::Link>>>
  where
    H: PunchHost,
    S: PunchSignal,
  {
    let dst_li = self.collect_dst_li(ctx, remote_sync_li);
    let target_cnt = link_li.len().min(dst_li.len()).max(1);
    probe_udp_links(
      ctx,
      &mut link_li,
      &dst_li,
      UdpProbeCfg {
        target_cnt,
        burst_interval: self.burst_interval,
        partial_grace: self.partial_grace,
        // Probe diagonally `(link_i -> dst_i)` first so multi-port pools form disjoint 5-tuples.
        ping_per_tick: 1,
      },
    )
    .await
  }
}

impl<H: PunchHost> PunchStrategy<H> for ConePuncher {
  fn method(&self) -> PunchMethod {
    PunchMethod::Cone
  }

  fn signal_range(&self) -> (u16, u16) {
    (*NS_PUNCH_CONE.start(), *NS_PUNCH_CONE.end())
  }

  async fn initiate<S: PunchSignal>(
    &self,
    ctx: &PunchContext<'_, H, S>,
  ) -> Result<Vec<PunchedPath<H::Link>>> {
    let (link_li, adv_li) = self.bind_and_collect(ctx).await?;
    send_ctl_encode(ctx, MSG_CONE_SYN, 1, &ConeAddrList(adv_li)).await?;
    let (_, remote_sync): (_, ConeAddrList) = recv_ctl_decode(ctx, MSG_CONE_ACK).await?;
    self.run_probe(ctx, link_li, &remote_sync.0).await
  }

  async fn respond<S: PunchSignal>(
    &self,
    ctx: &PunchContext<'_, H, S>,
  ) -> Result<Vec<PunchedPath<H::Link>>> {
    let (req_id, remote_sync): (_, ConeAddrList) = recv_ctl_decode(ctx, MSG_CONE_SYN).await?;
    let (link_li, adv_li) = self.bind_and_collect(ctx).await?;
    send_ctl_encode(ctx, MSG_CONE_ACK, req_id, &ConeAddrList(adv_li)).await?;
    self.run_probe(ctx, link_li, &remote_sync.0).await
  }
}
