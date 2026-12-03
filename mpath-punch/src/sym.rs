//! Symmetric NAT UDP traversal strategy covering both `SymToCone`
//! (84-socket array vs an O(1) non-repeating port spray) and `BothEasySym`
//! (25 sockets aiming at one predicted port without advancing the NAT counter).

use std::time::Duration;

use mpath_codec::{
  Decode, Encode, Reader, Result as CodecResult, Writer, decode_vec_bounded, encode_slice,
};
use mpath_ctl::NS_PUNCH_SYM;
use mpath_link::{AsyncLink, LinkAddr};

use crate::{
  PunchContext, PunchHost, PunchMethod, PunchSignal, PunchStrategy, PunchedPath, Result,
  UdpProbeCfg, coord::is_usable_addr, port::PortSet, probe_udp_link_li, push_unique_addr,
  recv_ctl_decode, send_ctl_encode,
};

/// Initiator symmetric punch sync frame (`0x0300`).
pub const MSG_SYM_SYN: u16 = 0x0300;
/// Responder symmetric punch sync frame (`0x0301`).
pub const MSG_SYM_ACK: u16 = 0x0301;

/// EasyTier-style socket array used when the symmetric side must listen on many
/// simultaneous NAT mappings while the cone side sprays candidate ports.
pub const SYM_SOCKET_CNT: usize = 84;
/// EasyTier-style socket array used by `BothEasySym`; every socket aims at one
/// predicted peer port so no socket advances its own NAT allocation counter.
pub const BOTH_EASY_SYM_SOCKET_CNT: usize = 25;
/// Ports sprayed per `SymToCone` round, matching EasyTier's `600..=800` batch.
pub const SPRAY_PORT_CNT: usize = 700;
/// Allocation rounds between a peer's live STUN mapping and the predicted
/// `BothEasySym` port; multiplied by the observed stride so the prediction
/// tracks `+2` and `+3` allocators alike.
pub const DST_PORT_ROUND_CNT: i32 = 20;
/// Directed prediction window around a peer's STUN mapping for `SymToCone`.
const EASY_SYM_PORT_WINDOW: i32 = 50;

const MAX_SYNC_ADDR: usize = 16;
const EXT_PORT_BASE: i32 = 1024;
const EXT_PORT_RING_LEN: i32 = 65536 - EXT_PORT_BASE;

/// Predicts the peer's target external UDP port for `BothEasySym` many-to-one
/// punching by advancing `DST_PORT_ROUND_CNT` allocation rounds along the
/// observed signed stride, wrapping cleanly inside `1024..=65535`.
#[must_use]
pub(crate) fn predict_easy_sym_port(base_port: u16, stride: i16) -> u16 {
  let step = if stride == 0 { 1 } else { i32::from(stride) };
  ring_port(i32::from(base_port) + step * DST_PORT_ROUND_CNT)
}

/// Maps an arbitrary external-port candidate onto the usable `1024..=65535` ring.
fn ring_port(value: i32) -> u16 {
  let wrapped = (value - EXT_PORT_BASE).rem_euclid(EXT_PORT_RING_LEN);
  u16::try_from(EXT_PORT_BASE + wrapped).unwrap_or(EXT_PORT_BASE as u16)
}

/// Appends the `SymToCone` spray for one symmetric peer: directional stride
/// predictions first, then the symmetric neighbourhood, then a full-cycle LCG.
pub(crate) fn push_sym_spray_dst_li(
  dst_li: &mut Vec<LinkAddr>,
  template: LinkAddr,
  stride: i16,
  spray_cnt: usize,
  seed: u64,
) {
  let mut seen = PortSet::new();
  for addr in dst_li.iter() {
    if addr.kind == template.kind && addr.ip == template.ip {
      seen.insert(addr.port_hint);
    }
  }
  let base = i32::from(template.port_hint);
  let step = if stride == 0 { 1 } else { i32::from(stride) };
  let dir_cnt = (EASY_SYM_PORT_WINDOW / step.abs().max(1)).clamp(1, 64);
  for k in 1..=dir_cnt {
    let mut p = template;
    p.port_hint = ring_port(base + step * k);
    if seen.insert(p.port_hint) {
      dst_li.push(p);
    }
  }
  for delta in 1..=EASY_SYM_PORT_WINDOW {
    for signed in [base - delta, base + delta] {
      let mut p = template;
      p.port_hint = ring_port(signed);
      if seen.insert(p.port_hint) {
        dst_li.push(p);
      }
    }
  }
  let mut spray = PortSpray::new(seed);
  for _ in 0..spray_cnt.min(EXT_PORT_RING_LEN as usize) {
    let mut p = template;
    p.port_hint = spray.next_port();
    if seen.insert(p.port_hint) {
      dst_li.push(p);
    }
  }
}

/// O(1)-per-port full-cycle LCG emitting a non-repeating permutation of the
/// usable UDP external-port ring `1024..=65535`.
///
/// `MUL ≡ 1 (mod 4)` and `ADD` is odd, so the 16-bit state has the full `2^16`
/// period for every seed (Hull-Dobell). States below `1024` are skipped, which
/// yields every high port exactly once before the sequence repeats.
#[derive(Clone, Copy, Debug)]
pub struct PortSpray {
  state: u32,
}

impl PortSpray {
  /// Multiplicative constant `40509`, congruent to `1` modulo `4`.
  const MUL: u32 = 0x9E3D;
  /// Odd additive constant `12345`.
  const ADD: u32 = 0x3039;

  #[must_use]
  pub const fn new(seed: u64) -> Self {
    Self {
      state: (seed as u32) & 0xFFFF,
    }
  }

  /// Next port in the full-period permutation; never repeats before the ring
  /// is exhausted and never returns a privileged port.
  pub fn next_port(&mut self) -> u16 {
    loop {
      self.state = self.state.wrapping_mul(Self::MUL).wrapping_add(Self::ADD) & 0xFFFF;
      let port = self.state as u16;
      if port >= 1024 {
        return port;
      }
    }
  }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SymSync {
  stride: i16,
  addr_li: Vec<LinkAddr>,
}

impl Encode for SymSync {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.i16_be(self.stride)?;
    let cnt = self.addr_li.len().min(MAX_SYNC_ADDR);
    encode_slice(w, &self.addr_li[..cnt], MAX_SYNC_ADDR)
  }
}

impl<'de> Decode<'de> for SymSync {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let stride = r.i16_be()?;
    let addr_li = decode_vec_bounded(r, MAX_SYNC_ADDR)?;
    Ok(Self { stride, addr_li })
  }
}

/// Symmetric NAT hole-punching strategy (`SymToCone` and `BothEasySym`).
#[derive(Clone, Copy, Debug)]
pub struct SymPuncher {
  pub method: PunchMethod,
  pub sym_pool_cnt: usize,
  pub spray_cnt: usize,
  pub easy_pool_cnt: usize,
  pub burst_interval: Duration,
}

impl Default for SymPuncher {
  fn default() -> Self {
    Self::sym_to_cone()
  }
}

impl SymPuncher {
  /// Configured for asymmetric Symmetric-to-Cone NAT traversal.
  #[must_use]
  pub const fn sym_to_cone() -> Self {
    Self {
      method: PunchMethod::SymToCone,
      sym_pool_cnt: SYM_SOCKET_CNT,
      spray_cnt: SPRAY_PORT_CNT,
      easy_pool_cnt: BOTH_EASY_SYM_SOCKET_CNT,
      burst_interval: Duration::from_millis(15),
    }
  }

  /// Configured for mutual predictable-stride Symmetric-to-Symmetric NAT traversal.
  #[must_use]
  pub const fn both_easy_sym() -> Self {
    Self {
      method: PunchMethod::BothEasySym,
      ..Self::sym_to_cone()
    }
  }

  #[must_use]
  pub const fn method(&self) -> PunchMethod {
    self.method
  }

  #[must_use]
  pub const fn signal_range(&self) -> (u16, u16) {
    (*NS_PUNCH_SYM.start(), *NS_PUNCH_SYM.end())
  }

  async fn bind_role_link_li<H, S>(
    &self,
    ctx: &PunchContext<'_, H, S>,
  ) -> Result<(Vec<H::Link>, SymSync)>
  where
    H: PunchHost,
    S: PunchSignal,
  {
    let local_sym = ctx.local.nat.is_symmetric();
    let remote_sym = ctx.remote.nat.is_symmetric();
    let pool_cnt = if local_sym && remote_sym {
      self.easy_pool_cnt.max(1)
    } else if local_sym {
      self.sym_pool_cnt.max(1)
    } else {
      1
    };

    let link_li = ctx
      .host
      .bind_udp_pool(&ctx.default_udp_bind(), pool_cnt)
      .await?;

    let addr_li = if local_sym && remote_sym {
      // Do not STUN-probe the 25-socket array on symmetric NATs: doing so consumes
      // NAT mappings before punching starts and shifts every socket past +DST_PORT_ROUND_CNT.
      let mut out = Vec::new();
      for cand in &ctx.local.candidate_li {
        if out.len() >= MAX_SYNC_ADDR {
          break;
        }
        if cand.reflexive && cand.addr.kind.is_udp() && cand.addr.port_hint != 0 {
          push_unique_addr(&mut out, cand.addr);
        }
      }
      if out.is_empty() {
        for link in &link_li {
          if out.len() >= MAX_SYNC_ADDR {
            break;
          }
          let local = link.meta().local;
          if local.port_hint != 0 {
            push_unique_addr(&mut out, local);
          }
        }
      }
      out
    } else {
      ctx.collect_local_udp_addr_li(&link_li, local_sym, MAX_SYNC_ADDR)
    };
    Ok((
      link_li,
      SymSync {
        stride: ctx.local.stride,
        addr_li,
      },
    ))
  }

  fn build_dst_li<H, S>(
    &self,
    ctx: &PunchContext<'_, H, S>,
    remote_sync: &SymSync,
  ) -> (Vec<LinkAddr>, usize)
  where
    H: PunchHost,
    S: PunchSignal,
  {
    let local_sym = ctx.local.nat.is_symmetric();
    let remote_sym = ctx.remote.nat.is_symmetric();
    let mut base_li = Vec::new();
    for &addr in &remote_sync.addr_li {
      if addr.kind.is_udp() && is_usable_addr(&addr) {
        push_unique_addr(&mut base_li, addr);
      }
    }
    if base_li.is_empty() {
      for cand in &ctx.remote.candidate_li {
        if cand.addr.kind.is_udp() && is_usable_addr(&cand.addr) {
          push_unique_addr(&mut base_li, cand.addr);
        }
      }
    }
    if base_li.is_empty() {
      for &addr in &remote_sync.addr_li {
        if addr.kind.is_udp() {
          push_unique_addr(&mut base_li, addr);
        }
      }
    }
    let step = if remote_sync.stride != 0 {
      remote_sync.stride
    } else {
      ctx.remote.stride
    };

    if local_sym && remote_sym {
      // EasyTier `BothEasySym`: every socket in the 25-socket array aims at one
      // predicted public peer port. Reusing one destination keeps each socket's
      // NAT mapping fixed instead of advancing the allocator counter.
      let target_base = ctx
        .remote
        .candidate_li
        .iter()
        .find(|c| c.reflexive && c.addr.kind.is_udp() && is_usable_addr(&c.addr))
        .map(|c| c.addr)
        .or_else(|| base_li.first().copied());
      let mut dst_li = Vec::with_capacity(1);
      if let Some(mut candidate) = target_base {
        candidate.port_hint = predict_easy_sym_port(candidate.port_hint, step);
        dst_li.push(candidate);
      }
      return (dst_li, 1);
    }

    if !local_sym && remote_sym {
      // Cone side sprays destination ports on the symmetric peer's public IP:
      // cover the recent-STUN neighbourhood first, then walk an O(1) full-cycle
      // LCG permutation so a spray round never repeats a port.
      let mut dst_li = base_li.clone();
      if let Some(&template) = base_li
        .iter()
        .find(|a| is_usable_addr(a))
        .or_else(|| base_li.first())
      {
        let seed =
          ctx.session_token ^ ctx.local.nonce ^ ctx.remote.nonce ^ u64::from(template.port_hint);
        push_sym_spray_dst_li(&mut dst_li, template, step, self.spray_cnt, seed);
      }
      return (dst_li, self.spray_cnt.max(1));
    }

    // Sym side sends directly from its multi-socket array to the cone's fixed port.
    let ping_tick = base_li.len().max(1);
    (base_li, ping_tick)
  }

  async fn run_probe<H, S>(
    &self,
    ctx: &PunchContext<'_, H, S>,
    mut link_li: Vec<H::Link>,
    remote_sync: &SymSync,
  ) -> Result<Vec<PunchedPath<H::Link>>>
  where
    H: PunchHost,
    S: PunchSignal,
  {
    let (dst_li, ping_per_tick) = self.build_dst_li(ctx, remote_sync);
    probe_udp_link_li(
      ctx,
      &mut link_li,
      &dst_li,
      UdpProbeCfg {
        target_cnt: 1,
        burst_interval: self.burst_interval,
        partial_grace: Duration::from_millis(50),
        ping_per_tick,
      },
    )
    .await
  }
}

impl<H: PunchHost> PunchStrategy<H> for SymPuncher {
  fn method(&self) -> PunchMethod {
    self.method
  }

  fn signal_range(&self) -> (u16, u16) {
    (*NS_PUNCH_SYM.start(), *NS_PUNCH_SYM.end())
  }

  async fn initiate<S: PunchSignal>(
    &self,
    ctx: &PunchContext<'_, H, S>,
  ) -> Result<Vec<PunchedPath<H::Link>>> {
    let (link_li, local_sync) = self.bind_role_link_li(ctx).await?;
    send_ctl_encode(ctx, MSG_SYM_SYN, 1, &local_sync).await?;
    let (_, remote_sync): (_, SymSync) = recv_ctl_decode(ctx, MSG_SYM_ACK).await?;
    self.run_probe(ctx, link_li, &remote_sync).await
  }

  async fn respond<S: PunchSignal>(
    &self,
    ctx: &PunchContext<'_, H, S>,
  ) -> Result<Vec<PunchedPath<H::Link>>> {
    let (req_id, remote_sync): (_, SymSync) = recv_ctl_decode(ctx, MSG_SYM_SYN).await?;
    let (link_li, local_sync) = self.bind_role_link_li(ctx).await?;
    send_ctl_encode(ctx, MSG_SYM_ACK, req_id, &local_sync).await?;
    self.run_probe(ctx, link_li, &remote_sync).await
  }
}
