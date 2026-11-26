#![cfg_attr(docsrs, feature(doc_cfg))]

//! Symmetric NAT UDP traversal strategy covering both `SymToCone`
//! (socket-array vs random-port birthday spray) and `BothEasySym`
//! (monotonic stride port prediction).

use std::time::Duration;

use mpath_codec::{
  Decode, Encode, Reader, Result as CodecResult, Writer, decode_vec_bounded, encode_slice,
};
use mpath_ctl::NS_PUNCH_SYM;
use mpath_link::LinkAddr;
use mpath_punch::{
  PunchContext, PunchHost, PunchMethod, PunchSignal, PunchStrategy, PunchedPath, Result,
  UdpProbeCfg, probe_udp_links, push_unique_addr, recv_ctl_decode, send_ctl_encode,
};

/// Initiator symmetric punch sync frame (`0x0300`).
pub const MSG_SYM_SYN: u16 = 0x0300;
/// Responder symmetric punch sync frame (`0x0301`).
pub const MSG_SYM_ACK: u16 = 0x0301;

const MAX_SYNC_ADDR: usize = 16;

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
  pub stride_window: u16,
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
      sym_pool_cnt: 48,
      spray_cnt: 512,
      easy_pool_cnt: 1,
      stride_window: 32,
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

  async fn bind_role_links<H, S>(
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

    let addr_li = ctx.collect_local_udp_addr_li(&link_li, false, MAX_SYNC_ADDR);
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
      if addr.kind.is_udp() {
        push_unique_addr(&mut base_li, addr);
      }
    }
    if base_li.is_empty() {
      for cand in &ctx.remote.candidate_li {
        if cand.addr.kind.is_udp() {
          push_unique_addr(&mut base_li, cand.addr);
        }
      }
    }

    if local_sym && remote_sym {
      // Predict consecutive ports shifted by `remote_sync.stride` from one anchor.
      let step = i32::from(if remote_sync.stride != 0 {
        remote_sync.stride
      } else if ctx.remote.stride != 0 {
        ctx.remote.stride
      } else {
        1
      });
      let mut dst_li = Vec::new();
      if let Some(&base) = base_li.first() {
        let mut push_port = |port_i32: i32| {
          if (1024..=i32::from(u16::MAX)).contains(&port_i32) {
            let mut candidate = base;
            candidate.port_hint = port_i32 as u16;
            push_unique_addr(&mut dst_li, candidate);
          }
        };
        let base_port = i32::from(base.port_hint);
        // 1. Exact next-stride prediction for 1-RTT lockstep match on symmetric NAT.
        push_port(base_port + step);
        // 2. Direct anchor fallback for open/unmapped test hosts.
        push_port(base_port);
        // 3. Exact stride multiples k = 2..=stride_window.
        for k in 2..=i32::from(self.stride_window) {
          push_port(base_port + k * step);
        }
        // 4. Jitter neighbors around each stride step.
        for k in 1..=i32::from(self.stride_window) {
          for jitter in [-1i32, 1i32] {
            push_port(base_port + k * step + jitter);
          }
        }
      }
      return (dst_li, 1);
    }

    if !local_sym && remote_sym {
      // Cone side sprays destination ports on the symmetric peer's public IP:
      // cover recent-STUN neighborhood +/- 160 first, then uniformly sampled ports.
      let mut dst_li = base_li.clone();
      if let Some(&template) = base_li.first() {
        let base = i32::from(template.port_hint);
        for delta in 1..=160i32 {
          for signed in [base + delta, base - delta] {
            if (1024..=i32::from(u16::MAX)).contains(&signed) {
              let mut p = template;
              p.port_hint = signed as u16;
              push_unique_addr(&mut dst_li, p);
            }
          }
        }
        for _ in 0..self.spray_cnt {
          let mut p = template;
          p.port_hint = fastrand::u16(1024..=u16::MAX);
          push_unique_addr(&mut dst_li, p);
        }
      }
      return (dst_li, 64);
    }

    // Sym side sends directly from its multi-socket array to the cone's fixed port.
    let ping_tick = base_li.len().max(1);
    (base_li, ping_tick)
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
    let (mut link_li, local_sync) = self.bind_role_links(ctx).await?;
    send_ctl_encode(ctx, MSG_SYM_SYN, 1, &local_sync).await?;
    let (_, remote_sync): (_, SymSync) = recv_ctl_decode(ctx, MSG_SYM_ACK).await?;
    let (dst_li, ping_per_tick) = self.build_dst_li(ctx, &remote_sync);
    probe_udp_links(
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

  async fn respond<S: PunchSignal>(
    &self,
    ctx: &PunchContext<'_, H, S>,
  ) -> Result<Vec<PunchedPath<H::Link>>> {
    let (req_id, remote_sync): (_, SymSync) = recv_ctl_decode(ctx, MSG_SYM_SYN).await?;
    let (mut link_li, local_sync) = self.bind_role_links(ctx).await?;
    send_ctl_encode(ctx, MSG_SYM_ACK, req_id, &local_sync).await?;
    let (dst_li, ping_per_tick) = self.build_dst_li(ctx, &remote_sync);
    probe_udp_links(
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
