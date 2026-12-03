use std::time::{Duration, Instant};

use mpath_cc::mul_div;

use crate::{
  class::StreamClass,
  path::{LinkPath, PathState},
  session::{MpSession, Role, tx::LaneBudget},
  wire::DATA_HEAD_LEN,
};

const SEED_XMIT_MAX: u32 = 32;

const HOL_SKEW_PPM: u128 = 500_000;
const HOL_LAG_US: u64 = 20_000;
const HOL_CAP_BYTE_MIN: u64 = 256 * 1024;
const HOL_CAP_BYTE_MAX: u64 = 2 * 1024 * 1024;
const HEALTHY_LOSS_PPM: u32 = 400_000;

#[inline]
pub(crate) fn anti_amp_ok(session: &MpSession, path: &LinkPath, need: u64) -> bool {
  session.role() != Role::Server
    || path.validated
    || path.tx_unverified.saturating_add(need) <= path.rx_unverified.saturating_mul(3)
}

/// Scheduling parameters for [`best_path`].
#[derive(Clone, Copy)]
pub(crate) struct PathPick {
  pub class: StreamClass,
  pub need: usize,
  pub min_mtu: usize,
  pub allow_hol: bool,
}

pub(crate) fn best_path(
  session: &mut MpSession,
  pick: PathPick,
  now: Instant,
  now_ns: u64,
  budget: &mut LaneBudget,
) -> Option<usize> {
  let PathPick {
    class,
    need,
    min_mtu,
    allow_hol,
  } = pick;
  let rr = session.rr_path;
  let path_cnt = session.path_li.len();
  let seeding = session.seed_xmit_cnt < SEED_XMIT_MAX;
  let ordered =
    !seeding && !allow_hol && class != StreamClass::Control && session.next_stream_ordered(class);
  let need_u64 = u64::try_from(need).unwrap_or(u64::MAX);
  let peer_mtu = usize::from(session.peer_mtu());
  let mut saw_fresh_active = false;
  let mut saw_healthy_active = false;
  let mut best_active_fresh: Option<(usize, u64)> = None;
  let mut best_active_stale: Option<(usize, u64)> = None;
  let mut best_standby: Option<(usize, u64)> = None;
  let mut fastest: Option<(usize, u64, u64)> = None;
  let mut fastest_srtt = Duration::MAX;
  for off in 0..path_cnt {
    let i = (rr + off) % path_cnt;
    let payload_budget = session.path_payload_budget(i);
    if class != StreamClass::Control && payload_budget == 0 {
      continue;
    }
    let (state, path_mtu, decision, ctl_ok, amp_ok, stale, pto_backoff, bw, srtt, loss_ppm) = {
      let path = &session.path_li[i];
      let cc = path.lane_of(class);
      let decision = cc.decision(now);
      let max_need = u64::try_from(DATA_HEAD_LEN + payload_budget).unwrap_or(u64::MAX);
      let ctl_ok = class != StreamClass::Control || path.ctl_afford(max_need);
      (
        path.state,
        usize::from(path.mtu).min(peer_mtu),
        decision,
        ctl_ok,
        anti_amp_ok(session, path, need_u64),
        path.is_stale(class, now_ns),
        path.pto_backoff,
        path.sensor.bw_bps(),
        path.sensor.srtt(),
        cc.loss_ppm(),
      )
    };
    if !state.is_live() || (min_mtu > 0 && path_mtu < min_mtu) {
      continue;
    }
    if state == PathState::Active && !stale {
      saw_fresh_active = true;
      if pto_backoff < 3 {
        saw_healthy_active = true;
      }
    }
    if !ctl_ok || !amp_ok {
      continue;
    }
    let healthy =
      state == PathState::Active && !srtt.is_zero() && !stale && loss_ppm < HEALTHY_LOSS_PPM;
    let headroom = decision.cwnd.saturating_sub(decision.inflight);
    let eligible = decision.can_send
      && headroom >= need_u64
      && (class == StreamClass::Control
        || budget.avail(session, i, class, now)
          >= u64::try_from(payload_budget).unwrap_or(u64::MAX));
    if !healthy && !eligible {
      continue;
    }
    let eta = session.path_li[i].eta_us(class, need, now);
    if healthy {
      if fastest.is_none_or(|(_, fe, _)| eta < fe) {
        fastest = Some((i, eta, bw));
      }
      fastest_srtt = fastest_srtt.min(srtt);
    }
    if !eligible {
      continue;
    }
    if seeding && state == PathState::Active && !stale {
      session.seed_xmit_cnt += 1;
      session.rr_path = (i + 1) % path_cnt;
      return Some(i);
    }
    let slot = match (state, stale) {
      (PathState::Active, false) => &mut best_active_fresh,
      (PathState::Active, true) => &mut best_active_stale,
      (PathState::Standby, _) => &mut best_standby,
      _ => continue,
    };
    if slot.is_none_or(|(_, be)| eta < be) {
      *slot = Some((i, eta));
    }
  }
  let best = best_active_fresh
    .or(if saw_fresh_active {
      None
    } else {
      best_active_stale
    })
    .or(if saw_healthy_active {
      None
    } else {
      best_standby
    });
  let Some((chosen, chosen_eta)) = best else {
    if path_cnt > 0 {
      session.rr_path = (rr + 1) % path_cnt;
    }
    return None;
  };
  if ordered
    && let Some((fast_id, fast_eta, fast_bw)) = fastest
    && chosen != fast_id
    && fast_bw > 0
  {
    let chosen_srtt = session.path_li[chosen].sensor.srtt();
    let skewed = !fastest_srtt.is_zero()
      && chosen_srtt.as_micros() * 1_000_000
        >= fastest_srtt.as_micros() * (1_000_000 + HOL_SKEW_PPM);
    let lagging =
      chosen_eta > fast_eta.saturating_mul(2) && chosen_eta.saturating_sub(fast_eta) > HOL_LAG_US;
    if skewed || lagging {
      let queued = session.pending_tx_byte(class);
      let avail_wnd = session.peer_wnd.saturating_sub(session.peer_wnd_used);
      let fast_bdp = mul_div(
        fast_bw,
        u64::try_from(fastest_srtt.as_micros()).unwrap_or(u64::MAX),
        1_000_000,
      );
      let bdp_cap = fast_bdp
        .saturating_mul(2)
        .clamp(HOL_CAP_BYTE_MIN, HOL_CAP_BYTE_MAX);
      let cap = (avail_wnd / 4).min(bdp_cap);
      let hol_byte = mul_div(fast_bw, chosen_eta.saturating_sub(fast_eta), 1_000_000).min(queued);
      if hol_byte > cap {
        return None;
      }
    }
  }
  session.rr_path = (chosen + 1) % path_cnt;
  Some(chosen)
}

pub(crate) fn path_fits(path: &LinkPath, peer_mtu: usize, need: usize) -> bool {
  path.state.is_live() && usize::from(path.mtu).min(peer_mtu) >= need
}
