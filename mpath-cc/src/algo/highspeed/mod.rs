use std::time::Instant;

use super::{ECN_BETA_PPM, UNSET_US};
use crate::{
  AckSample, CongestionState, CoreState, MinMax, RateSample, micro, mul_div, mul_div_ppm,
};

mod filter;
mod probe;
mod window;

use filter::{BW_WIN, ExtraAcked, HsPhase};
use probe::PROBE_WAIT_MIN_MS;

const UNSET_MS: u64 = u64::MAX;
const UNSET_U32: u32 = u32::MAX;

#[inline]
const fn us_to_ms(us: u64) -> u64 {
  us / 1_000
}

/// Aspera FASP-style rate-decoupled BBRv3/Vivace/LADR controller state
/// with relative integer timestamps and O(1) Kathleen Nichols MinMax filters.
#[derive(Clone, Debug)]
pub(crate) struct HighspeedState {
  phase: HsPhase,
  using_delivery_round: bool,
  round_start: bool,
  full_bw_step: u8,
  loss_streak: u8,
  probe_up_step: u8,
  repeat_loss_cnt: u8,
  lt_is_locked: bool,
  lt_lock_round_cnt: u8,
  lt_lock_refine_cnt: u8,
  lt_probe_mul: u8,
  pre_lt_phase: HsPhase,
  round_cnt: u32,
  rtt_win_us: u32,
  prev_round_srtt_us: u32,
  prev_round_loss_ppm: u32,
  queue_grad_ppm: i32,
  loss_delta_ppm: i32,
  /// Loss classified as random this round: the path lost packets while its
  /// queue stayed flat, so the rate is compensated instead of cut.
  random_loss_ppm: u32,
  round_stamp_ms: u64,
  rtt_win_stamp_ms: u64,
  rtt_stamp_ms: u64,
  lo_stamp_ms: u64,
  /// Last CE-driven backoff; `UNSET_MS` until the first mark so an early
  /// mark is never swallowed by the loss cooldown seeded at startup.
  ecn_stamp_ms: u64,
  cycle_stamp_ms: u64,
  probe_rtt_until_ms: u64,
  /// Randomized ProbeBW DOWN/CRUISE span in milliseconds (draft BBRv3
  /// `pick_probe_wait`), redrawn every cycle.
  probe_wait_ms: u32,
  /// xorshift state seeding `probe_wait_ms`. It starts from the session clock
  /// (zero on a fresh controller); the per-flow divergence comes from
  /// `pick_probe_wait`, which mixes the live round clock, flight and window.
  rng: u32,
  loss_round_stamp_ms: u64,
  lt_lock_stamp_ms: u64,
  lt_settle_until_ms: u64,
  lt_cooldown_until_ms: u64,
  lt_lock_acked: u32,
  lt_lock_lost: u32,
  bw: u64,
  bw_win: MinMax,
  next_round_delivered: u64,
  full_bw: u64,
  extra: ExtraAcked,
  inflight_hi: u64,
  inflight_lo: u64,
  probe_up_cnt: u64,
  probe_up_byte: u64,
  prior_cwnd: u64,
  last_delivered: u64,
  last_delivered_time_us: u64,
  lt_interval_start_us: u64,
  lt_interval_base: u64,
  lt_prev_start_us: u64,
  lt_prev_base: u64,
  lt_last_delivered: u64,
  lt_sustained_bw: u64,
  lt_bw: u64,
  pre_lt_bw: u64,
  pre_lt_inflight_hi: u64,
  lt_verify_stamp_us: u64,
}

impl HighspeedState {
  #[must_use]
  pub(crate) fn new(core: &mut CoreState, now: Instant) -> Self {
    let now_us = core.rel_us(now);
    let now_ms = us_to_ms(now_us);
    Self {
      phase: HsPhase::Startup,
      using_delivery_round: false,
      round_start: false,
      full_bw_step: 0,
      loss_streak: 0,
      probe_up_step: 0,
      repeat_loss_cnt: 0,
      lt_is_locked: false,
      lt_lock_round_cnt: 0,
      lt_lock_refine_cnt: 0,
      lt_probe_mul: 1,
      pre_lt_phase: HsPhase::Startup,
      round_cnt: 0,
      rtt_win_us: UNSET_U32,
      prev_round_srtt_us: 0,
      prev_round_loss_ppm: 0,
      queue_grad_ppm: 0,
      loss_delta_ppm: 0,
      random_loss_ppm: 0,
      round_stamp_ms: now_ms,
      rtt_win_stamp_ms: now_ms,
      rtt_stamp_ms: now_ms,
      lo_stamp_ms: now_ms,
      ecn_stamp_ms: UNSET_MS,
      cycle_stamp_ms: now_ms,
      probe_rtt_until_ms: UNSET_MS,
      probe_wait_ms: PROBE_WAIT_MIN_MS,
      rng: (now_us as u32) | 1,
      loss_round_stamp_ms: now_ms,
      lt_lock_stamp_ms: now_ms,
      lt_settle_until_ms: now_ms,
      lt_cooldown_until_ms: now_ms,
      lt_lock_acked: 0,
      lt_lock_lost: 0,
      bw: 0,
      bw_win: MinMax::new(BW_WIN as u64),
      next_round_delivered: 0,
      full_bw: 0,
      extra: ExtraAcked::new(),
      inflight_hi: u64::MAX,
      inflight_lo: u64::MAX,
      probe_up_cnt: 0,
      probe_up_byte: 0,
      prior_cwnd: 0,
      last_delivered: 0,
      last_delivered_time_us: UNSET_US,
      lt_interval_start_us: UNSET_US,
      lt_interval_base: 0,
      lt_prev_start_us: UNSET_US,
      lt_prev_base: 0,
      lt_last_delivered: 0,
      lt_sustained_bw: 0,
      lt_bw: 0,
      pre_lt_bw: 0,
      pre_lt_inflight_hi: u64::MAX,
      lt_verify_stamp_us: now_us,
    }
  }

  pub(crate) fn from_core(core: &mut CoreState, now: Instant) -> Self {
    // A Fixed controller stores an absolute rate in `pacing_gain_ppm`; reliable
    // links set it near `u32::MAX` to disable pacing. Never seed a bandwidth
    // estimator with that sentinel: clamp to 4x the cwnd-derived rate and let
    // Startup re-learn when no RTT sample exists yet.
    let srtt_us = micro(core.srtt);
    let ceiling = if srtt_us == 0 {
      0
    } else {
      mul_div(core.cwnd, 1_000_000, srtt_us).saturating_mul(4)
    };
    let bw = core.pacing_rate.min(ceiling);
    let prev_round_srtt_us = u32::try_from(micro(core.srtt)).unwrap_or(u32::MAX - 1);
    let prev_round_loss_ppm = core.loss_ppm;
    let rtt_win_us = core
      .min_rtt
      .filter(|d| !d.is_zero())
      .map_or(UNSET_U32, |d| {
        u32::try_from(micro(d)).unwrap_or(u32::MAX - 1)
      });
    core.set_burst_cap(core.cfg.burst_byte_max);
    core.restart_pacing(now);
    let now_us = core.rel_us(now);
    let mut state = Self {
      bw,
      bw_win: MinMax::filled(bw, now_us, BW_WIN as u64),
      full_bw: bw,
      rtt_win_us,
      prev_round_srtt_us,
      prev_round_loss_ppm,
      ..Self::new(core, now)
    };
    let phase = match core.state {
      CongestionState::SlowStart => HsPhase::Startup,
      _ => HsPhase::ProbeBwDown,
    };
    state.set_phase(core, phase);
    state
  }

  pub(crate) fn on_ack_rate(
    &mut self,
    core: &mut CoreState,
    sample: &AckSample,
    rate: Option<RateSample>,
    app_limited: bool,
  ) {
    let now_us = core.rel_us(sample.now);
    let now_ms = us_to_ms(now_us);
    let is_app_limited = match rate {
      Some(rs) if rs.valid => rs.is_app_limited,
      _ => app_limited,
    };
    core.note_ack(sample);
    self.advance_round(core, now_ms, rate);
    self.check_probe_rtt(core, now_ms);
    self.update_min_rtt(core, now_ms, sample.rtt);
    self.update_bw(core, sample, rate, is_app_limited);
    self.update_lt_sampler(core, sample, is_app_limited);
    self.update_extra(core, sample, is_app_limited);
    self.check_startup(core, now_ms, is_app_limited);
    self.check_drain(core, now_ms);
    self.update_probe_bw(core, now_ms, u64::from(sample.acked_byte), is_app_limited);
    self.grow_window(core, sample);
    if self.round_start {
      if self.lt_is_locked {
        self.verify_lt_lock(core, now_us);
      } else {
        self.maybe_lock_policer(core, now_us);
      }
      self.recover_inflight_lo(core);
      self.maybe_trim_ladr_vivace(core, now_us);
      self.repeat_loss_cnt = 0;
    }
    core.clamp_cwnd();
    self.bound_cwnd(core);
    self.update_pacing(core);
  }

  pub(crate) fn on_loss_detail(
    &mut self,
    core: &mut CoreState,
    sample: &crate::LossSample,
    repeat_loss: bool,
  ) {
    let now_us = core.rel_us(sample.now);
    let now_ms = us_to_ms(now_us);
    core.note_loss(sample);
    if self.lt_is_locked && !sample.persistent {
      self.lt_lock_lost = self.lt_lock_lost.saturating_add(sample.lost_byte);
    }
    if !sample.persistent {
      self.maybe_lock_policer(core, now_us);
    }
    if repeat_loss {
      self.repeat_loss_cnt = self.repeat_loss_cnt.saturating_add(1);
    }
    if self.phase == HsPhase::ProbeRtt {
      self.abort_probe_rtt(core, now_ms);
    }
    let queue_spike = self.is_queue_spike(core);
    let congestion_coupled = sample.persistent || (self.phase != HsPhase::Startup && queue_spike);
    if !congestion_coupled {
      self.maybe_trim_ladr_vivace(core, now_us);
      core.clamp_cwnd();
      self.bound_cwnd(core);
      return;
    }
    self.tighten_inflight_lo(core, now_ms);
    self.advance_loss_round(core, now_ms);
    let tuning = core.tuning;
    if self.loss_streak >= tuning.loss_round_streak_min && core.loss_ppm >= tuning.loss_thresh_ppm {
      self.back_down_inflight_hi(core, now_ms);
    }
    core.clamp_cwnd();
    self.bound_cwnd(core);
    self.update_pacing(core);
  }

  pub(crate) fn on_timeout(&mut self, core: &mut CoreState, now: Instant) {
    let now_us = core.rel_us(now);
    let now_ms = us_to_ms(now_us);
    let floor = core.cfg.min_cwnd.max(1);
    core.inflight = 0;
    core.cwnd = floor;
    core.ssthresh = floor;
    self.inflight_lo = u64::MAX;
    self.probe_up_cnt = 0;
    self.probe_up_byte = 0;
    self.probe_up_step = 0;
    self.prior_cwnd = 0;
    self.probe_rtt_until_ms = UNSET_MS;
    self.set_phase(core, HsPhase::ProbeBwDown);
    self.cycle_stamp_ms = now_ms;
    if self.using_delivery_round {
      self.bw_win.reset_time(u64::from(self.round_cnt));
    } else {
      self.bw_win.reset_time(now_us);
    }
    self.round_stamp_ms = now_ms;
    self.loss_round_stamp_ms = now_ms;
    self.loss_streak = 0;
    self.last_delivered = 0;
    self.last_delivered_time_us = UNSET_US;
    self.prev_round_srtt_us = u32::try_from(micro(core.srtt)).unwrap_or(u32::MAX - 1);
    self.prev_round_loss_ppm = core.loss_ppm;
    self.repeat_loss_cnt = 0;
    self.queue_grad_ppm = 0;
    self.loss_delta_ppm = 0;
    self.random_loss_ppm = 0;
    self.lt_interval_start_us = UNSET_US;
    self.lt_interval_base = 0;
    self.lt_prev_start_us = UNSET_US;
    self.lt_prev_base = 0;
    self.lt_last_delivered = 0;
    self.lt_sustained_bw = 0;
    self.lt_is_locked = false;
    self.lt_bw = 0;
    self.pre_lt_bw = 0;
    self.pre_lt_inflight_hi = u64::MAX;
    self.pre_lt_phase = HsPhase::Startup;
    self.lt_lock_stamp_ms = now_ms;
    self.lt_verify_stamp_us = now_us;
    self.lt_settle_until_ms = now_ms;
    self.lt_lock_round_cnt = 0;
    self.lt_lock_refine_cnt = 0;
    self.lt_lock_acked = 0;
    self.lt_lock_lost = 0;
    self.lt_cooldown_until_ms = now_ms;
    self.lt_probe_mul = 1;
    self.extra.reset();
    core.restart_pacing(now);
    self.update_pacing(core);
  }

  pub(crate) fn on_ecn_ce(&mut self, core: &mut CoreState, now: Instant) {
    let now_ms = us_to_ms(core.rel_us(now));
    let span_ms = us_to_ms(micro(core.srtt)).max(10);
    if self.ecn_stamp_ms != UNSET_MS && now_ms.saturating_sub(self.ecn_stamp_ms) < span_ms {
      return;
    }
    self.ecn_stamp_ms = now_ms;
    self.lo_stamp_ms = now_ms;
    if self.phase == HsPhase::ProbeRtt {
      self.abort_probe_rtt(core, now_ms);
    } else if self.phase == HsPhase::Startup {
      self.set_phase(core, HsPhase::ProbeBwDown);
      self.cycle_stamp_ms = now_ms;
    }
    let floor = core.cfg.min_cwnd.max(1);
    let base = core.cwnd.min(self.inflight_lo);
    let trimmed = mul_div_ppm(base, ECN_BETA_PPM).max(floor);
    self.inflight_lo = trimmed;
    core.cwnd = trimmed;
    core.clamp_cwnd();
    self.bound_cwnd(core);
    self.update_pacing(core);
  }
}
