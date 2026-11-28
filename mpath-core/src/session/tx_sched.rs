use std::time::{Duration, Instant};

use mpath_cc::{MSS_BYTE, mul_div};

use super::{
  handshake::{HELLO_RTX_MAX, HELLO_RTX_NS},
  rx::early_nack,
  tx::LaneBudget,
  tx_data::{RTX_CTL_ESCAPE_MAX, RTX_DATA_ESCAPE_MAX},
};
use crate::{
  class::StreamClass,
  path::{LinkPath, PathState, UNSET_NS, abs_instant},
  session::{MpSession, Role, SACK_REFRESH, SessionState},
  wire::{DATA_HEAD_LEN, HEADER_LEN},
};

const PACING_WAKE_FLOOR: Duration = Duration::from_micros(150);
const PACING_WAKE_FLOOR_NS: u64 = 150_000;
const SEED_XMIT_MAX: u32 = 32;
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

const HOL_SKEW_PPM: u128 = 500_000;
const HOL_LAG_US: u64 = 20_000;
const HOL_CAP_BYTE_MIN: u64 = 256 * 1024;
const HOL_CAP_BYTE_MAX: u64 = 2 * 1024 * 1024;
const HEALTHY_LOSS_PPM: u32 = 400_000;

#[inline]
fn anti_amp_ok(session: &MpSession, path: &LinkPath, need: u64) -> bool {
  session.role() != Role::Server
    || path.validated
    || path.tx_unverified.saturating_add(need) <= path.rx_unverified.saturating_mul(3)
}

pub(crate) fn best_path(
  session: &mut MpSession,
  class: StreamClass,
  need: usize,
  now: Instant,
  now_ns: u64,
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
        path.is_stale(class, now_ns),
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
  // Pacing is accounted by `on_sent_at` when the packet is emitted, exactly
  // like fresh data. A strict `pacing_wait_for` gate here made retransmissions
  // need a few more bytes of EDT credit than the data path, so fresh data
  // always won the release instant and a queued retransmission starved forever.
  if headroom >= need_u64 {
    // Fresh data gates on its payload budget, not the full wire size; use the
    // same credit floor so a retransmission is not a few bytes stricter and
    // loses the release instant to a new-data packet forever.
    let floor = u64::try_from(session.path_payload_budget(path_id))
      .unwrap_or(0)
      .max(1);
    if budget.avail(session, path_id, class, now) >= need_u64.min(floor) {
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

#[derive(Clone, Copy)]
pub(crate) struct ReinjectReq {
  pub class: StreamClass,
  pub need: usize,
  pub home: usize,
  pub try_cnt: u8,
  pub escape: usize,
}

pub(crate) fn reinject_path(
  session: &MpSession,
  req: ReinjectReq,
  now: Instant,
  _now_ns: u64,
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
    let tier = (u64::from(stale_rx) << 1) | u64::from(path.state == PathState::Standby);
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
  if (!session.pending_ctl.is_empty() || !session.pending_skip.is_empty()) && ctl_sendable(session)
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
        push!(abs_instant(
          session.base,
          sent.sent_ns.saturating_add(HELLO_RTX_NS)
        ));
      }
    }
  }
  for (path_id, path) in session.path_li.iter().enumerate() {
    if !path.reliable
      && path.state.is_live()
      && let Some((_, sent)) = path.oldest_entry()
      && !sent.is_handshake()
    {
      let pto_ns = u64::try_from(path.effective_pto(sent.class).as_nanos()).unwrap_or(u64::MAX);
      push!(abs_instant(
        session.base,
        sent.sent_ns.saturating_add(pto_ns)
      ));
    }
    if path.rcv.ack_due {
      if ack_ready_now(session, path_id) {
        push!(now);
      } else if path.rcv.ack_from_ns == UNSET_NS {
        push!(now + session.cfg.ack_delay);
      } else {
        push!(abs_instant(
          session.base,
          path.rcv.ack_from_ns.saturating_add(ack_delay_ns),
        ));
      }
    }
    if path.rcv.bm.has_ooo() {
      if path.rcv.last_ack_at_ns == UNSET_NS {
        push!(now);
      } else {
        push!(abs_instant(
          session.base,
          path.rcv.last_ack_at_ns.saturating_add(refresh_ns),
        ));
      }
    }
    if session.is_active()
      && path.state == PathState::Probe
      && (path.activate_try_cnt < ACTIVATE_TRY_MAX || session.has_other_live_path(path_id))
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
    if path.state == PathState::Active
      && !path.reliable
      && let Some(at_ns) = path.pmtud.next_at(!path.may_fragment)
    {
      push!(abs_instant(session.base, at_ns));
    }
    if session.is_active() && path.state.is_live() {
      // Wake up when this lane's own keepalive becomes due, so standby lanes stay warm.
      let ka_ns = u64::try_from(session.cfg.keepalive.as_nanos()).unwrap_or(u64::MAX);
      let last_activity = if path.rcv.last_recv_ns == UNSET_NS {
        path.lane_ka_at_ns
      } else {
        path.rcv.last_recv_ns.min(path.lane_ka_at_ns)
      };
      let due_ns = last_activity.saturating_add(ka_ns);
      // A zero keepalive disables lane pings entirely; never schedule a wake for it.
      if ka_ns > 0 && due_ns < UNSET_NS - 1 {
        push!(abs_instant(session.base, due_ns));
      }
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
            let wait_ns = mul_div(deficit, 1_000_000_000, rate);
            let wait = Duration::from_nanos(wait_ns.clamp(PACING_WAKE_FLOOR_NS, 5_000_000));
            push!(now + wait);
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
  if session.is_active() && !session.cfg.idle_timeout.is_zero() {
    let idle_at = session.last_recv + session.cfg.idle_timeout;
    if idle_at > now {
      push!(idle_at);
    }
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
  for (idx, path) in session.path_li.iter().enumerate() {
    if !path.state.is_live() {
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
    if ctl_wait_ns == 0 {
      return Some(now);
    }
    let pace_wait_ns =
      u64::try_from(lane.pacing_wait_for(need_u64, now).as_nanos()).unwrap_or(u64::MAX);
    let wait_ns = ctl_wait_ns.max(pace_wait_ns);
    if wait_ns > 0 {
      let at = now + Duration::from_nanos(wait_ns).max(PACING_WAKE_FLOOR);
      if best.is_none_or(|cur| at < cur) {
        best = Some(at);
      }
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
fn ctl_sendable(session: &MpSession) -> bool {
  for path in &session.path_li {
    // A control packet never exceeds one full wire packet.
    let need = u64::from(HEADER_LEN as u16).saturating_add(u64::from(path.mtu));
    if anti_amp_ok(session, path, need) {
      return true;
    }
  }
  false
}
