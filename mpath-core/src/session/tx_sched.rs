use std::time::{Duration, Instant};

use mpath_cc::MSS_BYTE;

use super::{
  rx::early_nack,
  tx::LaneBudget,
  tx_data::{RTX_CTL_ESCAPE_MAX, RTX_DATA_ESCAPE_MAX},
};
use crate::{
  class::StreamClass,
  path::{INLINE_SKIP_LEN, LinkPath, PathState},
  session::{MpSession, SACK_REFRESH, SessionState},
  wire::{DATA_HEAD_LEN, HEADER_LEN},
};

/// Floor PTO so zero-RTT handshakes still retransmit.
const PTO_MIN: Duration = Duration::from_millis(20);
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
/// Ceiling on bytes parked behind a blocking lane before the scheduler waits.
const HOL_CAP_BYTE: u64 = 2 * 1024 * 1024;
/// Loss rate above which a lane is too unreliable to count as healthy.
const HEALTHY_LOSS_PPM: u32 = 400_000;

/// Best active path for `class`. Seeding first rotates through fresh paths so
/// every lane produces an RTT and rate sample; afterwards the pacing-open path
/// with the minimum loss-penalized [`LinkPath::eta_us`] wins (ECF: earliest
/// completion first, so a 10 ms LAN lane outranks a 100 ms public one).
///
/// Ordered streams add a BLEST head-of-line guard: when the chosen lane is
/// much slower than the fastest healthy lane, the ordered stream may only ride
/// it while the bytes that would queue behind it fit the receiver's reorder
/// budget. Otherwise the scheduler waits for the fast lane instead of parking
/// a slow fragment in front of everything that follows it.
pub(crate) fn best_path(
  session: &mut MpSession,
  class: StreamClass,
  need: usize,
  now: Instant,
  budget: &mut LaneBudget,
) -> Option<usize> {
  let rr = session.rr_path;
  let path_cnt = session.path_li.len();
  let payload_budget = usize::from(session.min_active_mtu())
    .saturating_sub(HEADER_LEN + DATA_HEAD_LEN + 1 + INLINE_SKIP_LEN);
  let seeding = session.seed_xmit_cnt < SEED_XMIT_MAX;
  let ordered = !seeding && class != StreamClass::Control && session.next_stream_ordered(class);
  let need_u64 = u64::try_from(need).unwrap_or(u64::MAX);
  let mut best: Option<(usize, u64)> = None;
  let mut fastest: Option<(usize, u64, u64)> = None;
  let mut fastest_srtt = Duration::MAX;
  for off in 0..path_cnt {
    let i = (rr + off) % path_cnt;
    let (active, decision, ctl_ok, eta, bw, srtt, healthy) = {
      let path = &session.path_li[i];
      let cc = path.lane_of(class);
      let decision = cc.decision(now);
      let max_need = u64::try_from(DATA_HEAD_LEN + payload_budget).unwrap_or(u64::MAX);
      let ctl_ok = class != StreamClass::Control || path.ctl_afford(max_need);
      let srtt = path.sensor.srtt();
      let stale = path
        .oldest_entry()
        .is_some_and(|(_, s)| now.saturating_duration_since(s.at) >= cc.pto());
      let healthy = !srtt.is_zero() && !stale && cc.snapshot().loss_ppm < HEALTHY_LOSS_PPM;
      (
        path.state == PathState::Active,
        decision,
        ctl_ok,
        path.eta_us(class, need, now),
        path.sensor.bw_bps(),
        srtt,
        healthy,
      )
    };
    if !active || !ctl_ok {
      continue;
    }
    if healthy {
      if fastest.is_none_or(|(_, fe, _)| eta < fe) {
        fastest = Some((i, eta, bw));
      }
      fastest_srtt = fastest_srtt.min(srtt);
    }
    let headroom = decision.cwnd.saturating_sub(decision.inflight);
    if !decision.can_send || headroom < need_u64 {
      continue;
    }
    let mss_floor = u64::try_from(payload_budget).unwrap_or(u64::MAX);
    if class != StreamClass::Control && budget.avail(session, i, class, now) < mss_floor {
      continue;
    }
    if seeding {
      session.seed_xmit_cnt += 1;
      session.rr_path = (i + 1) % path_cnt;
      return Some(i);
    }
    if best.is_none_or(|(_, be)| eta < be) {
      best = Some((i, eta));
    }
  }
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
      && u128::from(chosen_srtt.as_micros() as u64) * 1_000_000
        >= u128::from(fastest_srtt.as_micros() as u64) * (1_000_000 + HOL_SKEW_PPM);
    let lagging =
      chosen_eta > fast_eta.saturating_mul(2) && chosen_eta.saturating_sub(fast_eta) > HOL_LAG_US;
    if skewed || lagging {
      let queued = session.pending_tx_byte(class);
      let avail_wnd = session.peer_wnd.saturating_sub(session.peer_wnd_used);
      let cap = (avail_wnd / 4 * 3).min(HOL_CAP_BYTE);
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

fn path_fits(path: &LinkPath, peer_mtu: usize, need: usize) -> bool {
  path.state == PathState::Active && usize::from(path.mtu).min(peer_mtu) >= need
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RtxTier {
  Blocked,
  Escape,
  InWindow,
}

fn rtx_tier(
  session: &MpSession,
  path_id: usize,
  class: StreamClass,
  need_u64: u64,
  escape: usize,
  now: Instant,
  budget: &mut LaneBudget,
) -> RtxTier {
  let path = &session.path_li[path_id];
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

fn rotated_pick<F: FnMut(usize) -> bool>(
  start: usize,
  path_cnt: usize,
  skip: usize,
  mut pred: F,
) -> Option<usize> {
  for off in 0..path_cnt {
    let i = (start + off) % path_cnt;
    if i != skip && pred(i) {
      return Some(i);
    }
  }
  None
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
/// `InWindow` over `Escape`, and avoids `home` while another eligible path fits.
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
  let peer_mtu = usize::from(session.peer_mtu());
  let need_u64 = u64::try_from(need).unwrap_or(u64::MAX);
  let fits = |i: usize| path_fits(&session.path_li[i], peer_mtu, need);
  if try_cnt >= 2 && path_cnt > 0 {
    let start = (home + usize::from(try_cnt)) % path_cnt;
    if let Some(i) = rotated_pick(start, path_cnt, home, |i| {
      fits(i) && rtx_tier(session, i, class, need_u64, escape, now, budget) == RtxTier::InWindow
    }) {
      return Some(i);
    }
    if let Some(i) = rotated_pick(start, path_cnt, home, |i| {
      fits(i) && rtx_tier(session, i, class, need_u64, escape, now, budget) == RtxTier::Escape
    }) {
      return Some(i);
    }
    return (home < path_cnt
      && fits(home)
      && rtx_tier(session, home, class, need_u64, escape, now, budget) != RtxTier::Blocked)
      .then_some(home);
  }
  let mut best_in_window: Option<(usize, u64)> = None;
  let mut best_escape: Option<(usize, u64)> = None;
  for i in 0..path_cnt {
    if i == home || !fits(i) {
      continue;
    }
    let tier = rtx_tier(session, i, class, need_u64, escape, now, budget);
    if tier == RtxTier::Blocked {
      continue;
    }
    let eta = session.path_li[i].eta_us(class, need, now);
    let target = match tier {
      RtxTier::InWindow => &mut best_in_window,
      RtxTier::Escape => &mut best_escape,
      RtxTier::Blocked => unreachable!(),
    };
    if target.is_none_or(|(_, b)| eta < b) {
      *target = Some((i, eta));
    }
  }
  if let Some((i, _)) = best_in_window.or(best_escape) {
    return Some(i);
  }
  (home < path_cnt
    && fits(home)
    && rtx_tier(session, home, class, need_u64, escape, now, budget) != RtxTier::Blocked)
    .then_some(home)
}

/// Picks up to two healthiest active paths for cross-path SNACK emission,
/// ranked by `Control`-lane ETA (combining RTT and loss penalty).
pub(crate) fn best_ack_path(
  session: &MpSession,
  src_path_id: usize,
  now: Instant,
) -> (usize, Option<usize>) {
  let mut first: Option<(usize, u64)> = None;
  let mut second: Option<(usize, u64)> = None;
  for (i, path) in session.path_li.iter().enumerate() {
    if path.state != PathState::Active {
      continue;
    }
    let eta = path.eta_us(StreamClass::Control, 64, now);
    if first.is_none_or(|(_, best)| eta < best) {
      second = first;
      first = Some((i, eta));
    } else if second.is_none_or(|(_, best)| eta < best) {
      second = Some((i, eta));
    }
  }
  match first {
    Some((primary, _)) => (primary, second.map(|(idx, _)| idx)),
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
  }
  for (path_id, path) in session.path_li.iter().enumerate() {
    if !path.reliable
      && let Some((_, sent)) = path.oldest_entry()
      && !sent.is_handshake()
    {
      let pto = path.lane_of(sent.class).pto().max(PTO_MIN);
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
      && path.activate_try_cnt < ACTIVATE_TRY_MAX
    {
      match path.activate_at {
        Some(at) => push!(at + activate_backoff(path.activate_try_cnt)),
        None => push!(now),
      }
    }
    if path.state == PathState::Active
      && let Some(at) = path.pmtud.next_at()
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
    for path in &session.path_li {
      if path.state != PathState::Active || path.reliable {
        continue;
      }
      let decision = path.lane_of(class).decision(now);
      if decision.can_send {
        if decision.pacing_delay > Duration::ZERO {
          push!(now + decision.pacing_delay.max(PACING_WAKE_FLOOR));
        } else if class != StreamClass::Control {
          let payload_floor = u64::from(
            session
              .min_active_mtu()
              .saturating_sub((HEADER_LEN + DATA_HEAD_LEN + 1 + INLINE_SKIP_LEN) as u16),
          );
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
  if session.is_active() {
    let idle_at = session.last_recv + session.cfg.idle_timeout;
    if idle_at > now {
      push!(idle_at);
    }
  }
  best
}
