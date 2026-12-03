use mpath_codec::{Decode, Encode, Reader, Result as CodecResult, Writer};
use mpath_ctl::ControlMsg;
use mpath_link::LinkAddr;

use crate::{
  PunchMethod, PunchProfile, PunchSignal,
  coord::{exchange_ctl, is_usable_addr},
  error::{Error, Result},
  push_unique_addr, select_punch_method,
  sym::{predict_easy_sym_port, push_sym_spray_dst_li},
};

/// Control message carrying simultaneous IPv4 and IPv6 [`PunchProfile`] advertisements.
pub const MSG_DUAL_PROFILE: u16 = 0x0101;

/// Address family tag for concurrent dual-stack hole-punching lanes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DualFamily {
  V4,
  V6,
}

/// One of the four independent punch lanes raced by [`build_family_dst_li`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PunchLane {
  PublicV4,
  PublicV6,
  PrivateV4,
  PrivateV6,
}

impl PunchLane {
  /// Address family carried by this lane.
  #[must_use]
  pub const fn family(self) -> DualFamily {
    match self {
      Self::PublicV4 | Self::PrivateV4 => DualFamily::V4,
      Self::PublicV6 | Self::PrivateV6 => DualFamily::V6,
    }
  }

  /// True for LAN/private lanes that are only useful on a shared link.
  #[must_use]
  pub const fn is_private(self) -> bool {
    matches!(self, Self::PrivateV4 | Self::PrivateV6)
  }
}

/// Simultaneous public/private IPv4 and IPv6 hole-punch profiles exchanged once
/// prior to racing all four lanes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DualStackProfile {
  pub v4: Option<PunchProfile>,
  pub v6: Option<PunchProfile>,
  pub private_v4: Option<PunchProfile>,
  pub private_v6: Option<PunchProfile>,
}

fn encode_opt_profile(w: &mut Writer<'_>, prof: Option<&PunchProfile>) -> CodecResult<()> {
  match prof {
    Some(p) => {
      w.bool(true)?;
      p.encode(w)
    }
    None => w.bool(false),
  }
}

fn decode_opt_profile(r: &mut Reader<'_>) -> CodecResult<Option<PunchProfile>> {
  if r.bool()? {
    Ok(Some(PunchProfile::decode(r)?))
  } else {
    Ok(None)
  }
}

impl Encode for DualStackProfile {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    encode_opt_profile(w, self.v4.as_ref())?;
    encode_opt_profile(w, self.v6.as_ref())?;
    encode_opt_profile(w, self.private_v4.as_ref())?;
    encode_opt_profile(w, self.private_v6.as_ref())
  }
}

impl<'de> Decode<'de> for DualStackProfile {
  fn decode(r: &mut Reader<'_>) -> CodecResult<Self> {
    let v4 = decode_opt_profile(r)?;
    let v6 = decode_opt_profile(r)?;
    let private_v4 = decode_opt_profile(r)?;
    let private_v6 = decode_opt_profile(r)?;
    Ok(Self {
      v4,
      v6,
      private_v4,
      private_v6,
    })
  }
}

/// Zero-overhead [`PunchSignal`] used by detached per-family UDP punch workers after
/// [`exchange_dual_profile`] has already completed control-plane negotiation.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoopSignal;

impl PunchSignal for NoopSignal {
  async fn send_msg(&self, _msg: &ControlMsg) -> Result<()> {
    Err(Error::Timeout)
  }

  async fn recv_msg(&self) -> Result<ControlMsg> {
    Err(Error::Timeout)
  }
}

/// Exchanges [`DualStackProfile`] once over `signal` so IPv4 and IPv6 punch tasks run concurrently
/// without interleaving extra control messages on a shared channel.
pub async fn exchange_dual_profile<S: PunchSignal>(
  signal: &S,
  local: &DualStackProfile,
  req_id: u32,
) -> Result<DualStackProfile> {
  exchange_ctl(signal, MSG_DUAL_PROFILE, req_id, local).await
}

/// Derives prioritized target endpoints `(dst_li, ping_per_tick)` for one address family
/// purely from exchanged [`PunchProfile`] metadata, enabling zero-signaling dual-stack racing.
///
/// `_stride_window` is retained for callers that still size their own prediction
/// window; `BothEasySym` now uses the EasyTier single-port offset instead.
#[must_use]
pub fn build_family_dst_li(
  local: &PunchProfile,
  remote: &PunchProfile,
  spray_cnt: usize,
  _stride_window: u16,
) -> (Vec<LinkAddr>, usize) {
  let mut dst_li = Vec::new();
  for cand in &remote.candidate_li {
    if is_usable_addr(&cand.addr) {
      push_unique_addr(&mut dst_li, cand.addr);
    }
  }
  if dst_li.is_empty() {
    return (dst_li, 1);
  }

  let method = select_punch_method(local.nat, remote.nat);
  match method {
    PunchMethod::BothEasySym => {
      // Many-to-one: every socket of the peer's 25-socket array aims at this
      // single predicted port, so no socket advances its own NAT counter.
      let target_base = remote
        .candidate_li
        .iter()
        .find(|c| c.reflexive && is_usable_addr(&c.addr))
        .map(|c| c.addr)
        .or_else(|| dst_li.first().copied());
      if let Some(mut c) = target_base {
        c.port_hint = predict_easy_sym_port(c.port_hint, remote.stride);
        dst_li.clear();
        dst_li.push(c);
      }
      (dst_li, 1)
    }
    PunchMethod::SymToCone if !local.nat.is_symmetric() && remote.nat.is_symmetric() => {
      let template = remote
        .candidate_li
        .iter()
        .find(|c| c.reflexive && is_usable_addr(&c.addr))
        .or_else(|| remote.candidate_li.iter().find(|c| is_usable_addr(&c.addr)))
        .map(|c| c.addr);
      if let Some(tpl) = template {
        let seed = local.nonce ^ remote.nonce ^ u64::from(tpl.port_hint);
        push_sym_spray_dst_li(&mut dst_li, tpl, remote.stride, spray_cnt, seed);
      }
      (dst_li, spray_cnt.max(1))
    }
    _ => {
      let tick = dst_li.len().clamp(1, 8);
      (dst_li, tick)
    }
  }
}
