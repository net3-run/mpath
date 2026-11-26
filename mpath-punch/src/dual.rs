use mpath_codec::{Decode, Encode, Reader, Result as CodecResult, Writer};
use mpath_ctl::{ControlMsg, Error as CtlError, decode_payload, encode_payload_vec};
use mpath_link::LinkAddr;

use crate::{
  PunchMethod, PunchProfile, PunchSignal,
  error::{Error, Result},
  push_unique_addr, select_punch_method,
};

/// Control message carrying simultaneous IPv4 and IPv6 [`PunchProfile`] advertisements.
pub const MSG_DUAL_PROFILE: u16 = 0x0101;

/// Address family tag for concurrent dual-stack hole-punching lanes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DualFamily {
  V4,
  V6,
}

/// Simultaneous IPv4 and IPv6 hole-punch profiles exchanged once prior to racing both stacks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DualStackProfile {
  pub v4: Option<PunchProfile>,
  pub v6: Option<PunchProfile>,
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
    encode_opt_profile(w, self.v6.as_ref())
  }
}

impl<'de> Decode<'de> for DualStackProfile {
  fn decode(r: &mut Reader<'_>) -> CodecResult<Self> {
    let v4 = decode_opt_profile(r)?;
    let v6 = decode_opt_profile(r)?;
    Ok(Self { v4, v6 })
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
  let payload = encode_payload_vec(local)?;
  signal
    .send_msg(&ControlMsg::new(MSG_DUAL_PROFILE, req_id, payload))
    .await?;
  let reply = signal.recv_msg().await?;
  if reply.kind != MSG_DUAL_PROFILE {
    return Err(Error::Ctl(CtlError::UnexpectedKind {
      expected: MSG_DUAL_PROFILE,
      got: reply.kind,
    }));
  }
  Ok(decode_payload(&reply.payload)?)
}

/// Derives prioritized target endpoints `(dst_li, ping_per_tick)` for one address family
/// purely from exchanged [`PunchProfile`] metadata, enabling zero-signaling dual-stack racing.
#[must_use]
pub fn build_family_dst_li(
  local: &PunchProfile,
  remote: &PunchProfile,
  spray_cnt: usize,
  stride_window: u16,
) -> (Vec<LinkAddr>, usize) {
  let mut dst_li = Vec::new();
  for cand in &remote.candidate_li {
    if cand.addr.port_hint != 0 {
      push_unique_addr(&mut dst_li, cand.addr);
    }
  }
  if dst_li.is_empty() {
    return (dst_li, 1);
  }

  let method = select_punch_method(local.nat, remote.nat);
  match method {
    PunchMethod::BothEasySym => {
      let step = i32::from(if remote.stride != 0 { remote.stride } else { 1 });
      if let Some(&base) = dst_li.first() {
        let base_port = i32::from(base.port_hint);
        let mut push_port = |port_i32: i32| {
          if (1024..=i32::from(u16::MAX)).contains(&port_i32) {
            let mut c = base;
            c.port_hint = port_i32 as u16;
            push_unique_addr(&mut dst_li, c);
          }
        };
        push_port(base_port + step);
        push_port(base_port);
        for k in 1..=i32::from(stride_window) {
          push_port(base_port + k * step);
          push_port(base_port + k * step - 1);
          push_port(base_port + k * step + 1);
        }
      }
      (dst_li, 4)
    }
    PunchMethod::SymToCone if !local.nat.is_symmetric() && remote.nat.is_symmetric() => {
      let template = remote
        .candidate_li
        .iter()
        .find(|c| c.reflexive && c.addr.port_hint != 0)
        .or_else(|| remote.candidate_li.iter().find(|c| c.addr.port_hint != 0))
        .map(|c| c.addr);
      if let Some(tpl) = template {
        let base = i32::from(tpl.port_hint);
        for delta in 1..=160i32 {
          for signed in [base + delta, base - delta] {
            if (1024..=i32::from(u16::MAX)).contains(&signed) {
              let mut p = tpl;
              p.port_hint = signed as u16;
              push_unique_addr(&mut dst_li, p);
            }
          }
        }
        for _ in 0..spray_cnt {
          let mut p = tpl;
          p.port_hint = fastrand::u16(1024..=u16::MAX);
          push_unique_addr(&mut dst_li, p);
        }
      }
      (dst_li, 32)
    }
    _ => {
      let tick = dst_li.len().clamp(1, 8);
      (dst_li, tick)
    }
  }
}
