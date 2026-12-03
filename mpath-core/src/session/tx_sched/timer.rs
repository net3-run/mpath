use std::time::{Duration, Instant};

use mpath_cc::{MSS_BYTE, mul_div};

use super::path::{anti_amp_ok, path_fits};
use crate::{
  class::StreamClass,
  path::{LinkPath, PathState, UNSET_NS, abs_instant},
  session::{
    MpSession, SACK_REFRESH, SessionState,
    handshake::{HELLO_RTX_MAX, HELLO_RTX_NS},
    rx::early_nack,
    rx_seq::RTX_CAP,
  },
  wire::{DATA_HEAD_LEN, HEADER_LEN},
};

const PACING_WAKE_FLOOR: Duration = Duration::from_micros(150);
const PACING_WAKE_FLOOR_NS: u64 = 150_000;
pub(crate) const ACTIVATE_TRY_MAX: u8 = 6;
const ACTIVATE_BASE_NS: u64 = 100_000_000;
const ACTIVATE_CAP_NS: u64 = 2_000_000_000;
const STALE_RX_NS: u64 = 500_000_000;

#[must_use]
pub(crate) fn activate_backoff_ns(try_cnt: u8) -> u64 {
  if try_cnt == 0 {
    return 0;
  }
  let shift = u32::from((try_cnt - 1).min(4));
  ACTIVATE_BASE_NS
    .saturating_mul(1u64 << shift)
    .min(ACTIVATE_CAP_NS)
}

#[must_use]
pub(crate) fn best_ack_path(
  session: &MpSession,
  src_path_id: usize,
  now: Instant,
) -> (usize, Option<usize>) {
  let newest_recv_ns = session
    .path_li
    .iter()
    .filter(|p| p.state.is_live() && p.rcv.last_recv_ns != UNSET_NS)
    .map(|p| p.rcv.last_recv_ns)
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
    let stale_rx = newest_recv_ns.is_some_and(|newest| {
      path.rcv.last_recv_ns == UNSET_NS
        || newest.saturating_sub(path.rcv.last_recv_ns) > STALE_RX_NS
    });
    let amp_blocked = !anti_amp_ok(session, path, 64);
    let tier = (u64::from(amp_blocked) << 2)
      | (u64::from(stale_rx) << 1)
      | u64::from(path.state == PathState::Standby);
    let eta = path.eta_us(StreamClass::Control, 64, now);
    push_cand(i, eta, tier);
  }
  match best[0] {
    Some((primary, _)) => (primary, best[1].map(|(idx, _)| idx)),
    None => (src_path_id, None),
  }
}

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
  let need = HEADER_LEN + job.body.wire_len();
  let need_u64 = u64::try_from(need).unwrap_or(u64::MAX);
  let peer_mtu = usize::from(session.peer_mtu());
  if job.class == StreamClass::Control {
    let sendable = session
      .path_li
      .iter()
      .any(|p| path_fits(p, peer_mtu, need) && anti_amp_ok(session, p, need_u64));
    return sendable.then_some(now + PACING_WAKE_FLOOR);
  }
  let window_eligible = |p: &LinkPath| {
    if !anti_amp_ok(session, p, need_u64) {
      return false;
    }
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

pub(crate) fn next_timer(session: &MpSession, now: Instant) -> Option<Instant> {
  if session.is_closed() && !session.close_pending() {
    return None;
  }
  let mut best: Option<Instant> = None;
  let ack_delay_ns = u64::try_from(session.cfg.ack_delay.as_nanos()).unwrap_or(u64::MAX);
  let refresh_ns =
    u64::try_from(session.cfg.ack_delay.max(SACK_REFRESH).as_nanos()).unwrap_or(u64::MAX);
  macro_rules! push {
    ($t:expr) => {{
      let t: Instant = $t;
      if best.is_none_or(|b| t < b) {
        best = Some(t);
      }
    }};
  }
  if session.close_pending() {
    push!(now);
  }
  if (!session.pending_ctl.is_empty() || !session.pending_skip.is_empty())
    && ctl_sendable(session, now)
  {
    push!(now);
  }
  if let Some(deadline) = rtx_next_deadline(session, now) {
    push!(deadline);
  }
  if session.state() == SessionState::Handshaking {
    if !session.cfg.handshake_timeout.is_zero()
      && let Some(hs_at) = session.base.checked_add(session.cfg.handshake_timeout)
    {
      push!(hs_at);
    }
    for path in &session.path_li {
      if !path.reliable
        && let Some((_, sent)) = path.oldest_entry()
        && sent.is_handshake()
        && sent.nack_cnt < HELLO_RTX_MAX
      {
        push!(abs_instant(
          session.base,
          sent.sent_ns.saturating_add(HELLO_RTX_NS)
        ));
      }
    }
  }
  for (path_id, path) in session.path_li.iter().enumerate() {
    if !path.reliable
      && session.rtx_li.len() < RTX_CAP
      && (path.state.is_live() || path.state == PathState::Draining)
      && let Some((_, sent)) = path.flight.oldest_non_handshake_entry()
    {
      let pto_ns = u64::try_from(path.effective_pto(sent.class).as_nanos()).unwrap_or(u64::MAX);
      push!(abs_instant(
        session.base,
        sent.sent_ns.saturating_add(pto_ns)
      ));
    }
    let has_ooo = path.rcv.bm.has_ooo();
    if path.rcv.ack_due || has_ooo {
      let ack_target = if has_ooo {
        let (pid, _) = best_ack_path(session, path_id, now);
        session.path_li.get(pid).unwrap_or(path)
      } else {
        path
      };
      if anti_amp_ok(session, ack_target, 32) {
        if path.rcv.ack_due {
          if ack_ready_now(session, path_id) {
            push!(now);
          } else if path.rcv.ack_from_ns == UNSET_NS {
            if let Some(ack_at) = now.checked_add(session.cfg.ack_delay) {
              push!(ack_at);
            }
          } else {
            push!(abs_instant(
              session.base,
              path.rcv.ack_from_ns.saturating_add(ack_delay_ns),
            ));
          }
        }
        if has_ooo {
          if path.rcv.last_ack_at_ns == UNSET_NS {
            push!(now);
          } else {
            push!(abs_instant(
              session.base,
              path.rcv.last_ack_at_ns.saturating_add(refresh_ns),
            ));
          }
        }
      }
    }
    if session.is_active()
      && path.state == PathState::Probe
      && ((path.activate_try_cnt < ACTIVATE_TRY_MAX
        && anti_amp_ok(session, path, (HEADER_LEN + 11) as u64))
        || (path.activate_try_cnt >= ACTIVATE_TRY_MAX && session.has_other_live_path(path_id)))
    {
      if path.activate_at_ns == UNSET_NS {
        push!(now);
      } else {
        push!(abs_instant(
          session.base,
          path
            .activate_at_ns
            .saturating_add(activate_backoff_ns(path.activate_try_cnt)),
        ));
      }
    }
    if path.state == PathState::Active && !path.reliable {
      let ceiling = u64::from(session.path_mtu_ceiling(path));
      let allow_probe = !path.may_fragment && anti_amp_ok(session, path, ceiling);
      if let Some(at_ns) = path.pmtud.next_at(allow_probe) {
        push!(abs_instant(session.base, at_ns));
      }
    }
    if session.is_active() && path.state.is_live() {
      // Wake up when this lane's own keepalive becomes due, so standby lanes stay warm.
      let ka_ns = u64::try_from(session.cfg.keepalive.as_nanos()).unwrap_or(u64::MAX);
      let last_activity = path.last_lane_activity_ns();
      let due_ns = last_activity.saturating_add(ka_ns);
      // A zero keepalive disables lane pings entirely; never schedule a wake for it.
      if ka_ns > 0 && due_ns < UNSET_NS - 1 {
        push!(abs_instant(session.base, due_ns));
      }
    }
  }
  if session.peer_wnd_used < session.peer_wnd {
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
            let room = decision.cwnd.saturating_sub(decision.inflight);
            let burst = u64::from(decision.burst_byte_max);
            let rate = path.lane_of(class).pacing_rate();
            if room >= payload_floor && burst < payload_floor && rate > 0 {
              let deficit = payload_floor.saturating_sub(burst);
              let wait_ns = mul_div(deficit, 1_000_000_000, rate);
              let wait = Duration::from_nanos(wait_ns.clamp(PACING_WAKE_FLOOR_NS, 5_000_000));
              push!(now + wait);
            }
          }
        }
      }
    }
  }
  if session.is_active()
    && let Some(at) = dgram_wake(session, now)
  {
    push!(at);
  }
  if session.is_active()
    && !session.cfg.idle_timeout.is_zero()
    && let Some(idle_at) = session.last_recv.checked_add(session.cfg.idle_timeout)
  {
    push!(idle_at);
  }
  best
}

/// Earliest wake that can release a queued datagram.
///
/// Returning `Some(now)` unconditionally made `next_timer` spin while every path
/// was pacing-, cwnd- or anti-amplification-blocked. Instead, only an eligible
/// path wakes immediately; a pacing debt schedules its release time, and a cwnd
/// or anti-amplification block waits for inbound packets (ACKs) to wake the loop.
fn dgram_wake(session: &MpSession, now: Instant) -> Option<Instant> {
  // `refill_ctl` credits whole microseconds, so a one-microsecond floor is
  // enough to release the first byte of a deficit.
  const CTL_REFILL_NS_MIN: u64 = 1_000;
  const NANO_PER_SEC: u64 = 1_000_000_000;
  let data = session.pending_dgram.front()?;
  let need = HEADER_LEN + 3 + data.len();
  let need_u64 = u64::try_from(need).unwrap_or(u64::MAX);
  let mut best: Option<Instant> = None;
  let peer_mtu = usize::from(session.peer_mtu());
  for (idx, path) in session.path_li.iter().enumerate() {
    if !path.state.is_live() || usize::from(path.mtu).min(peer_mtu) < need {
      continue;
    }
    let budget = session.path_payload_budget(idx);
    let max_need = u64::try_from(DATA_HEAD_LEN + budget).unwrap_or(u64::MAX);
    let ctl_wait_ns = if path.ctl_afford(max_need) {
      0
    } else if session.cfg.control_bps == 0 {
      // The bucket never refills; only `control_bps` can fix this.
      continue;
    } else {
      let deficit = max_need.saturating_sub(path.ctl_byte);
      mul_div(deficit, NANO_PER_SEC, session.cfg.control_bps).max(CTL_REFILL_NS_MIN)
    };
    if !anti_amp_ok(session, path, need_u64) {
      continue;
    }
    let lane = path.lane_of(StreamClass::Control);
    let decision = lane.decision(now);
    if !decision.can_send || decision.cwnd.saturating_sub(decision.inflight) < need_u64 {
      // Only an ACK can reopen the window; never schedule a timer for it.
      continue;
    }
    let pace_wait_ns =
      u64::try_from(lane.pacing_wait_for(need_u64, now).as_nanos()).unwrap_or(u64::MAX);
    let wait_ns = ctl_wait_ns.max(pace_wait_ns);
    if wait_ns == 0 {
      return Some(now);
    }
    let at = now + Duration::from_nanos(wait_ns).max(PACING_WAKE_FLOOR);
    if best.is_none_or(|cur| at < cur) {
      best = Some(at);
    }
  }
  best
}

/// Whether a queued control packet or `SkipSeq` can leave right now.
///
/// `flush_pending_ctl`/`flush_pending_skip` only fail on anti-amplification
/// (or a missing path), which no timer can lift: only inbound bytes grow the
/// 3x allowance. Waking at `now` in that state busy-spins the driver, so the
/// caller must let an inbound packet schedule the retry instead.
fn ctl_sendable(session: &MpSession, now: Instant) -> bool {
  if let Some(&(path_id, ..)) = session.pending_ctl.front()
    && let Some(path) = session.path_li.get(path_id)
    && !path.retired
  {
    // A control packet never exceeds one full wire packet.
    let need = u64::from(path.mtu).min(64);
    if anti_amp_ok(session, path, need) {
      return true;
    }
  }
  if !session.pending_skip.is_empty() && !session.path_li.is_empty() {
    let (path_id, _) = best_ack_path(session, 0, now);
    if let Some(path) = session.path_li.get(path_id)
      && !path.retired
    {
      let need = u64::from(path.mtu)
        .min(32)
        .max(u64::from(HEADER_LEN as u16));
      if anti_amp_ok(session, path, need) {
        return true;
      }
    }
  }
  false
}
