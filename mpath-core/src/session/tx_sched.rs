use std::time::{Duration, Instant};

use mpath_cc::MSS_BYTE;

use super::{
  handshake::{HELLO_RTX, HELLO_RTX_MAX},
  rx::early_nack,
  tx::LaneBudget,
  tx_data::{RTX_CTL_ESCAPE_MAX, RTX_DATA_ESCAPE_MAX},
};
use crate::{
  class::StreamClass,
  path::{LinkPath, PathState},
  session::{MpSession, Role, SACK_REFRESH, SessionState},
  wire::{DATA_HEAD_LEN, HEADER_LEN},
};

/// Floor wake-up interval for paced timer scheduling to avoid sub-150us spin wakes.
const PACING_WAKE_FLOOR: Duration = Duration::from_micros(150);
const PACING_WAKE_FLOOR_NS: u64 = 150_000;
/// Send calls spent seeding every path before ETA scheduling kicks in.
const SEED_XMIT_MAX: u32 = 32;
/// Exponential-backoff probe limit for reactivating `Probe` paths.
pub(crate) const ACTIVATE_TRY_MAX: u8 = 6;
/// Initial reactivation probe spacing before doubling up to 2s.
const ACTIVATE_BASE: Duration = Duration::from_millis(100);
const ACTIVATE_CAP: Duration = Duration::from_secs(2);

/// Exponential backoff wait before emitting reactivation probe `try_cnt`.
#[must_use]
pub(crate) fn activate_backoff(try_cnt: u8) -> Duration {
  if try_cnt == 0 {
    return Duration::ZERO;
  }
  let shift = u32::from((try_cnt - 1).min(4));
  ACTIVATE_BASE
    .saturating_mul(1u32 << shift)
    .min(ACTIVATE_CAP)
}

/// RTT skew, in ppm over the fastest lane, at which a lane is HoL-blocking.
const HOL_SKEW_PPM: u128 = 500_000;
/// Completion lag in microseconds below which a slower lane is still useful.
const HOL_LAG_US: u64 = 20_000;
/// Dynamic BLEST reorder-buffer ceiling bounds (`2 * fast_BDP` clamped).
const HOL_CAP_BYTE_MIN: u64 = 256 * 1024;
const HOL_CAP_BYTE_MAX: u64 = 2 * 1024 * 1024;
/// Loss rate above which a lane is too unreliable to count as healthy.
const HEALTHY_LOSS_PPM: u32 = 400_000;

#[inline]
fn anti_amp_ok(session: &MpSession, path: &LinkPath, need: u64) -> bool {
  session.role() != Role::Server
    || path.validated
    || path.tx_unverified.saturating_add(need) <= path.rx_unverified.saturating_mul(3)
}

/// Best active path for `class`. Seeding first rotates through fresh paths so
/// every lane produces an RTT and rate sample; afterwards the pacing-open path
/// with the minimum loss-penalized [`LinkPath::eta_us`] wins (ECF: earliest
/// completion first, so a 10 ms LAN lane outranks a 100 ms public one).
///
/// Ordered streams add a dynamic BDP-scaled BLEST head-of-line guard; standby
/// (reliable TCP) paths only run when no healthy non-stale `Active` path is
/// schedulable.
pub(crate) fn best_path(
  session: &mut MpSession,
  class: StreamClass,
  need: usize,
  now: Instant,
  budget: &mut LaneBudget,
  allow_hol: bool,
) -> Option<usize> {
  let rr = session.rr_path;
  let path_cnt = session.path_li.len();
  let seeding = session.seed_xmit_cnt < SEED_XMIT_MAX;
  let ordered =
    !seeding && !allow_hol && class != StreamClass::Control && session.next_stream_ordered(class);
  let need_u64 = u64::try_from(need).unwrap_or(u64::MAX);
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
    let (state, decision, ctl_ok, amp_ok, stale, pto_backoff, bw, srtt, loss_ppm) = {
      let path = &session.path_li[i];
      let cc = path.lane_of(class);
      let decision = cc.decision(now);
      let max_need = u64::try_from(DATA_HEAD_LEN + payload_budget).unwrap_or(u64::MAX);
      let ctl_ok = class != StreamClass::Control || path.ctl_afford(max_need);
      (
        path.state,
        decision,
        ctl_ok,
        anti_amp_ok(session, path, need_u64),
        path.is_stale(class, now),
        path.pto_backoff,
        path.sensor.bw_bps(),
        path.sensor.srtt(),
        cc.loss_ppm(),
      )
    };
    if !state.is_live() {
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
      let fast_bdp =
        u128::from(fast_bw).saturating_mul(u128::from(fastest_srtt.as_micros() as u64)) / 1_000_000;
      let bdp_cap = u64::try_from(fast_bdp.saturating_mul(2))
        .unwrap_or(HOL_CAP_BYTE_MAX)
        .clamp(HOL_CAP_BYTE_MIN, HOL_CAP_BYTE_MAX);
      let cap = (avail_wnd / 4).min(bdp_cap);
      // Bytes the fast lane would deliver while the slow fragment is in flight.
      let hol_byte = (u128::from(fast_bw)
        .saturating_mul(u128::from(chosen_eta.saturating_sub(fast_eta)))
        / 1_000_000)
        .min(u128::from(queued));
      if hol_byte > u128::from(cap) {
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RtxTier {
  Blocked,
  Escape,
  InWindow,
}

pub(crate) fn rtx_tier(
  session: &MpSession,
  path_id: usize,
  class: StreamClass,
  need_u64: u64,
  escape: usize,
  now: Instant,
  budget: &mut LaneBudget,
) -> RtxTier {
  let path = &session.path_li[path_id];
  if !anti_amp_ok(session, path, need_u64) {
    return RtxTier::Blocked;
  }
  if path.reliable {
    return RtxTier::InWindow;
  }
  let lane = path.lane_of(class);
  let d = lane.decision(now);
  let headroom = d.cwnd.saturating_sub(d.inflight);
  if class == StreamClass::Control {
    return if headroom >= need_u64 {
      RtxTier::InWindow
    } else if escape < RTX_CTL_ESCAPE_MAX {
      RtxTier::Escape
    } else {
      RtxTier::Blocked
    };
  }
  if !lane.pacing_wait_for(need_u64, now).is_zero() {
    return RtxTier::Blocked;
  }
  if headroom >= need_u64 {
    if budget.avail(session, path_id, class, now) >= need_u64 {
      RtxTier::InWindow
    } else {
      RtxTier::Blocked
    }
  } else if escape < RTX_DATA_ESCAPE_MAX
    && (d.inflight < d.cwnd.saturating_add(MSS_BYTE) || d.inflight == 0)
  {
    RtxTier::Escape
  } else {
    RtxTier::Blocked
  }
}

/// Reinjection request: the job's lane, wire need, home path, retry count and
/// the escape quota already spent this transmit call.
#[derive(Clone, Copy)]
pub(crate) struct ReinjectReq {
  pub class: StreamClass,
  pub need: usize,
  pub home: usize,
  pub try_cnt: u8,
  pub escape: usize,
}

/// Reinjection path choice: never returns a `Blocked` path, prefers
/// `InWindow > Escape` and `Active > Standby` ranked by `eta_us`, tie-breaking
/// across rotated offsets without blind non-home jumps.
pub(crate) fn reinject_path(
  session: &MpSession,
  req: ReinjectReq,
  now: Instant,
  budget: &mut LaneBudget,
) -> Option<usize> {
  let ReinjectReq {
    class,
    need,
    home,
    try_cnt,
    escape,
  } = req;
  let path_cnt = session.path_li.len();
  if path_cnt == 0 {
    return None;
  }
  let peer_mtu = usize::from(session.peer_mtu());
  let need_u64 = u64::try_from(need).unwrap_or(u64::MAX);
  let fits = |i: usize| path_fits(&session.path_li[i], peer_mtu, need);
  let start = (home + usize::from(try_cnt)) % path_cnt;
  // [0]=(Active,InWindow), [1]=(Active,Escape), [2]=(Standby,InWindow), [3]=(Standby,Escape).
  let mut best: [Option<(usize, u64)>; 4] = [None; 4];
  for off in 0..path_cnt {
    let i = (start + off) % path_cnt;
    if i == home || !fits(i) {
      continue;
    }
    let tier = rtx_tier(session, i, class, need_u64, escape, now, budget);
    let slot_idx = match (session.path_li[i].state, tier) {
      (PathState::Active, RtxTier::InWindow) => 0,
      (PathState::Active, RtxTier::Escape) => 1,
      (PathState::Standby, RtxTier::InWindow) => 2,
      (PathState::Standby, RtxTier::Escape) => 3,
      _ => continue,
    };
    let eta = session.path_li[i].eta_us(class, need, now);
    if best[slot_idx].is_none_or(|(_, b)| eta < b) {
      best[slot_idx] = Some((i, eta));
    }
  }
  if let Some((i, _)) = best.into_iter().flatten().next() {
    return Some(i);
  }
  (home < path_cnt
    && fits(home)
    && rtx_tier(session, home, class, need_u64, escape, now, budget) != RtxTier::Blocked)
    .then_some(home)
}

/// Picks up to two healthiest live paths for cross-path ACK/SNACK emission,
/// preferring recently active `Active` paths over stale-RX or `Standby` paths.
pub(crate) fn best_ack_path(
  session: &MpSession,
  src_path_id: usize,
  now: Instant,
) -> (usize, Option<usize>) {
  let newest_recv = session
    .path_li
    .iter()
    .filter(|p| p.state.is_live())
    .filter_map(|p| p.rcv.last_recv)
    .max();
  let mut best: [Option<(usize, u64)>; 2] = [None; 2];
  let mut push_cand = |idx: usize, eta: u64, key: u64| {
    let rank = (key << 48) | (eta.min((1u64 << 48) - 1));
    if best[0].is_none_or(|(_, r)| rank < r) {
      best[1] = best[0];
      best[0] = Some((idx, rank));
    } else if best[1].is_none_or(|(_, r)| rank < r) {
      best[1] = Some((idx, rank));
    }
  };
  for (i, path) in session.path_li.iter().enumerate() {
    if !path.state.is_live() {
      continue;
    }
    let stale_rx = newest_recv.is_some_and(|newest| {
      path
        .rcv
        .last_recv
        .is_none_or(|t| newest.saturating_duration_since(t) > Duration::from_millis(500))
    });
    let tier = (u64::from(stale_rx) << 1) | u64::from(path.state == PathState::Standby);
    let eta = path.eta_us(StreamClass::Control, 64, now);
    push_cand(i, eta, tier);
  }
  match best[0] {
    Some((primary, _)) => (primary, best[1].map(|(idx, _)| idx)),
    None => (src_path_id, None),
  }
}

/// True when `path_id` should transmit an ACK immediately rather than waiting `ack_delay`.
#[must_use]
pub(crate) fn ack_ready_now(session: &MpSession, path_id: usize) -> bool {
  let Some(path) = session.path_li.get(path_id) else {
    return false;
  };
  early_nack(session, path_id)
    || path.rcv.ack_immediate
    || (path.rcv.ack_due && path.rcv.ack_eliciting_cnt >= session.ack_every_thresh(path))
}

fn rtx_next_deadline(session: &MpSession, now: Instant) -> Option<Instant> {
  let job = session.rtx_li.front()?;
  if job.class == StreamClass::Control {
    return Some(now + PACING_WAKE_FLOOR);
  }
  let need = HEADER_LEN + job.body.wire_len();
  let need_u64 = u64::try_from(need).unwrap_or(u64::MAX);
  let peer_mtu = usize::from(session.peer_mtu());
  let window_eligible = |p: &LinkPath| {
    if p.reliable {
      return true;
    }
    let d = p.lane_of(job.class).decision(now);
    d.inflight < d.cwnd.saturating_add(MSS_BYTE) || d.inflight == 0
  };
  let has_other = session
    .path_li
    .iter()
    .enumerate()
    .any(|(i, p)| i != job.home && path_fits(p, peer_mtu, need) && window_eligible(p));
  let mut best_wait: Option<Duration> = None;
  for (i, p) in session.path_li.iter().enumerate() {
    if !path_fits(p, peer_mtu, need) || !window_eligible(p) || (has_other && i == job.home) {
      continue;
    }
    let lane = p.lane_of(job.class);
    let d = lane.decision(now);
    let wait = lane.pacing_wait_for(need_u64, now);
    let wake = if p.reliable || d.cwnd.saturating_sub(d.inflight) >= need_u64 {
      wait.clamp(PACING_WAKE_FLOOR, Duration::from_millis(5))
    } else {
      wait.clamp(Duration::from_millis(1), Duration::from_millis(5))
    };
    if best_wait.is_none_or(|b| wake < b) {
      best_wait = Some(wake);
    }
  }
  best_wait.map(|w| now + w)
}

/// Next deadline worth waking the driver for.
pub(crate) fn next_timer(session: &MpSession, now: Instant) -> Option<Instant> {
  let mut best: Option<Instant> = None;
  macro_rules! push {
    ($t:expr) => {{
      let t: Instant = $t;
      if best.is_none_or(|b| t < b) {
        best = Some(t);
      }
    }};
  }
  if session.close_pending() || !session.pending_ctl.is_empty() || !session.pending_skip.is_empty()
  {
    push!(now);
  }
  if let Some(deadline) = rtx_next_deadline(session, now) {
    push!(deadline);
  }
  if session.state() == SessionState::Handshaking {
    push!(session.base + session.cfg.handshake_timeout);
    for path in &session.path_li {
      if !path.reliable
        && let Some((_, sent)) = path.oldest_entry()
        && sent.is_handshake()
        && sent.nack_cnt < HELLO_RTX_MAX
      {
        push!(sent.at + HELLO_RTX);
      }
    }
  }
  for (path_id, path) in session.path_li.iter().enumerate() {
    if !path.reliable
      && path.state.is_live()
      && let Some((_, sent)) = path.oldest_entry()
      && !sent.is_handshake()
    {
      let pto = path.effective_pto(sent.class);
      push!(sent.at + pto);
    }
    if path.rcv.ack_due {
      if ack_ready_now(session, path_id) {
        push!(now);
      } else {
        let from = path.rcv.ack_from.unwrap_or(now);
        push!(from + session.cfg.ack_delay);
      }
    }
    if path.rcv.bm.has_ooo() {
      let refresh_span = session.cfg.ack_delay.max(SACK_REFRESH);
      match path.rcv.last_ack_at {
        Some(at) => push!(at + refresh_span),
        None => push!(now),
      }
    }
    if session.is_active()
      && path.state == PathState::Probe
      && (path.activate_try_cnt < ACTIVATE_TRY_MAX || session.has_other_live_path(path_id))
    {
      match path.activate_at {
        Some(at) => push!(at + activate_backoff(path.activate_try_cnt)),
        None => push!(now),
      }
    }
    if path.state == PathState::Active
      && !path.reliable
      && let Some(at) = path.pmtud.next_at(!path.may_fragment)
    {
      push!(at);
    }
  }
  for class in [
    StreamClass::Control,
    StreamClass::Highspeed,
    StreamClass::Smooth,
  ] {
    if !session.has_pending(class) {
      continue;
    }
    for (path_id, path) in session.path_li.iter().enumerate() {
      if path.state != PathState::Active || path.reliable {
        continue;
      }
      let decision = path.lane_of(class).decision(now);
      if decision.can_send {
        if decision.pacing_delay > Duration::ZERO {
          push!(now + decision.pacing_delay.max(PACING_WAKE_FLOOR));
        } else if class != StreamClass::Control {
          let payload_floor = u64::try_from(session.path_payload_budget(path_id)).unwrap_or(0);
          let burst = u64::from(decision.burst_byte_max);
          let rate = path.lane_of(class).pacing_rate();
          if burst < payload_floor && rate > 0 {
            let deficit = payload_floor.saturating_sub(burst);
            let wait_ns = u128::from(deficit).saturating_mul(1_000_000_000) / u128::from(rate);
            let wait = Duration::from_nanos(
              u64::try_from(wait_ns)
                .unwrap_or(1_000_000)
                .clamp(PACING_WAKE_FLOOR_NS, 5_000_000),
            );
            push!(now + wait);
          }
        }
      }
    }
  }
  if session.is_active() && !session.pending_dgram.is_empty() {
    push!(now);
  }
  if session.is_active() && !session.cfg.idle_timeout.is_zero() {
    let idle_at = session.last_recv + session.cfg.idle_timeout;
    if idle_at > now {
      push!(idle_at);
    }
  }
  best
}
