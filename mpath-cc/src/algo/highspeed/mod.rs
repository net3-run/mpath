use std::time::{Duration, Instant};

use super::ECN_BETA_PPM;
use crate::{AckSample, CongestionState, CoreState, WindowedMax, micro, mul_div};

mod filter;
mod probe;
mod window;

use filter::{BW_WIN, ExtraAcked, HsPhase, VIVACE_GRAD_THRESH_PPM, VIVACE_QUEUE_FLOOR};

/// Aspera FASP-style rate-decoupled BBRv3/Vivace/LADR controller state.
#[derive(Clone, Debug)]
pub(crate) struct HighspeedState {
  phase: HsPhase,
  bw: u64,
  bw_win: WindowedMax<BW_WIN>,
  full_bw: u64,
  full_bw_step: u8,
  round_stamp: Instant,
  round_start: bool,
  rtt_win: Duration,
  rtt_win_stamp: Instant,
  rtt_stamp: Instant,
  extra: ExtraAcked,
  inflight_hi: u64,
  inflight_lo: u64,
  probe_up_cnt: u64,
  probe_up_byte: u64,
  probe_up_step: u8,
  lo_stamp: Instant,
  cycle_stamp: Instant,
  probe_rtt_until: Option<Instant>,
  prior_cwnd: u64,
  last_delivered: u64,
  last_delivered_time: Option<Instant>,
  loss_streak: u8,
  loss_round_stamp: Instant,
  prev_round_srtt_us: u64,
  prev_round_loss_ppm: u32,
  repeat_loss_cnt: u32,
  queue_grad_ppm: i32,
  loss_delta_ppm: i32,
  /// Loss classified as random this round: the path lost packets while its
  /// queue stayed flat, so the rate is compensated instead of cut.
  random_loss_ppm: u32,
  lt_interval_start: Option<Instant>,
  lt_interval_base: u64,
  lt_prev_start: Option<Instant>,
  lt_prev_base: u64,
  lt_last_delivered: u64,
  lt_sustained_bw: u64,
  lt_is_locked: bool,
  lt_bw: u64,
  pre_lt_bw: u64,
  pre_lt_inflight_hi: u64,
  pre_lt_phase: HsPhase,
  lt_lock_stamp: Instant,
  lt_verify_stamp: Instant,
  lt_settle_until: Instant,
  lt_lock_rounds: u8,
  lt_lock_refines: u8,
  lt_lock_acked: u64,
  lt_lock_lost: u64,
  lt_cooldown_until: Instant,
  /// Escalating multiplier of the periodic policer-unlock probe (`1, 2, 4...`).
  lt_probe_mul: u32,
}

impl HighspeedState {
  #[must_use]
  pub(crate) fn new(_core: &mut CoreState, now: Instant) -> Self {
    Self {
      phase: HsPhase::Startup,
      bw: 0,
      bw_win: WindowedMax::new(now),
      full_bw: 0,
      full_bw_step: 0,
      round_stamp: now,
      round_start: false,
      rtt_win: Duration::MAX,
      rtt_win_stamp: now,
      rtt_stamp: now,
      extra: ExtraAcked::new(),
      inflight_hi: u64::MAX,
      inflight_lo: u64::MAX,
      probe_up_cnt: 0,
      probe_up_byte: 0,
      probe_up_step: 0,
      lo_stamp: now,
      cycle_stamp: now,
      probe_rtt_until: None,
      prior_cwnd: 0,
      last_delivered: 0,
      last_delivered_time: None,
      loss_streak: 0,
      loss_round_stamp: now,
      prev_round_srtt_us: 0,
      prev_round_loss_ppm: 0,
      repeat_loss_cnt: 0,
      queue_grad_ppm: 0,
      loss_delta_ppm: 0,
      random_loss_ppm: 0,
      lt_interval_start: None,
      lt_interval_base: 0,
      lt_prev_start: None,
      lt_prev_base: 0,
      lt_last_delivered: 0,
      lt_sustained_bw: 0,
      lt_is_locked: false,
      lt_bw: 0,
      pre_lt_bw: 0,
      pre_lt_inflight_hi: u64::MAX,
      pre_lt_phase: HsPhase::Startup,
      lt_lock_stamp: now,
      lt_verify_stamp: now,
      lt_settle_until: now,
      lt_lock_rounds: 0,
      lt_lock_refines: 0,
      lt_lock_acked: 0,
      lt_lock_lost: 0,
      lt_cooldown_until: now,
      lt_probe_mul: 1,
    }
  }

  pub(crate) fn from_core(core: &mut CoreState, now: Instant) -> Self {
    let bw = core.pacing_rate;
    let prev_round_srtt_us = micro(core.srtt);
    let prev_round_loss_ppm = core.loss_ppm;
    core.set_burst_cap(core.cfg.burst_byte_max);
    core.restart_pacing(now);
    let mut state = Self {
      bw,
      bw_win: WindowedMax::filled(bw, now),
      full_bw: bw,
      rtt_win: core.min_rtt.unwrap_or(Duration::MAX),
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

  pub(crate) fn on_ack_with(
    &mut self,
    core: &mut CoreState,
    sample: &AckSample,
    _owd: Option<Duration>,
    app_limited: bool,
  ) {
    let now = sample.now;
    core.note_ack(sample);
    self.advance_round(core, now);
    self.check_probe_rtt(core, now);
    self.update_min_rtt(core, now, sample.rtt);
    self.update_bw(core, sample, app_limited);
    self.update_lt_sampler(core, sample, app_limited);
    self.update_extra(core, sample, app_limited);
    self.check_startup(core, now, app_limited);
    self.check_drain(core, now);
    self.update_probe_bw(core, now, u64::from(sample.acked_byte), app_limited);
    self.grow_window(core, sample);
    if self.round_start {
      if self.lt_is_locked {
        self.verify_lt_lock(core, now);
      } else {
        self.maybe_lock_policer(core, now);
      }
      self.recover_inflight_lo(core);
      self.maybe_trim_ladr_vivace(core, now);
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
    let now = sample.now;
    core.note_loss(sample);
    if self.lt_is_locked && !sample.persistent {
      self.lt_lock_lost = self
        .lt_lock_lost
        .saturating_add(u64::from(sample.lost_byte));
    }
    if !sample.persistent {
      self.maybe_lock_policer(core, now);
    }
    if repeat_loss {
      self.repeat_loss_cnt = self.repeat_loss_cnt.saturating_add(1);
    }
    if self.phase == HsPhase::ProbeRtt {
      self.abort_probe_rtt(core, now);
    }
    let min_rtt = core.min_rtt();
    let q_delay = core.queue_delay();
    let queue_spike = !min_rtt.is_zero()
      && q_delay >= VIVACE_QUEUE_FLOOR
      && q_delay > min_rtt / 3
      && self.queue_grad_ppm > VIVACE_GRAD_THRESH_PPM;
    let congestion_coupled = sample.persistent || (self.phase != HsPhase::Startup && queue_spike);
    if !congestion_coupled {
      self.maybe_trim_ladr_vivace(core, now);
      core.clamp_cwnd();
      self.bound_cwnd(core);
      return;
    }
    self.tighten_inflight_lo(core, now);
    self.advance_loss_round(core, now);
    let tuning = core.tuning;
    if self.loss_streak >= tuning.loss_round_streak_min && core.loss_ppm >= tuning.loss_thresh_ppm {
      self.back_down_inflight_hi(core, now);
    }
    core.clamp_cwnd();
    self.bound_cwnd(core);
    self.update_pacing(core);
  }

  pub(crate) fn on_timeout(&mut self, core: &mut CoreState, now: Instant) {
    let floor = core.cfg.min_cwnd.max(1);
    core.inflight = 0;
    core.cwnd = floor;
    core.ssthresh = floor;
    self.inflight_lo = u64::MAX;
    self.probe_up_cnt = 0;
    self.probe_up_byte = 0;
    self.probe_up_step = 0;
    self.prior_cwnd = 0;
    self.probe_rtt_until = None;
    self.set_phase(core, HsPhase::ProbeBwDown);
    self.cycle_stamp = now;
    self.bw_win.reset_stamp(now);
    self.round_stamp = now;
    self.loss_round_stamp = now;
    self.loss_streak = 0;
    self.last_delivered = 0;
    self.last_delivered_time = None;
    self.prev_round_srtt_us = micro(core.srtt);
    self.prev_round_loss_ppm = core.loss_ppm;
    self.repeat_loss_cnt = 0;
    self.queue_grad_ppm = 0;
    self.loss_delta_ppm = 0;
    self.random_loss_ppm = 0;
    self.lt_interval_start = None;
    self.lt_interval_base = 0;
    self.lt_prev_start = None;
    self.lt_prev_base = 0;
    self.lt_last_delivered = 0;
    self.lt_sustained_bw = 0;
    self.lt_is_locked = false;
    self.lt_bw = 0;
    self.pre_lt_bw = 0;
    self.pre_lt_inflight_hi = u64::MAX;
    self.pre_lt_phase = HsPhase::Startup;
    self.lt_lock_stamp = now;
    self.lt_verify_stamp = now;
    self.lt_settle_until = now;
    self.lt_lock_rounds = 0;
    self.lt_lock_refines = 0;
    self.lt_lock_acked = 0;
    self.lt_lock_lost = 0;
    self.lt_cooldown_until = now;
    self.lt_probe_mul = 1;
    self.extra.reset();
    core.restart_pacing(now);
    self.update_pacing(core);
  }

  pub(crate) fn on_ecn_ce(&mut self, core: &mut CoreState, now: Instant) {
    let span = core.srtt.max(Duration::from_millis(10));
    if now.saturating_duration_since(self.lo_stamp) < span {
      return;
    }
    self.lo_stamp = now;
    if self.phase == HsPhase::Startup {
      self.set_phase(core, HsPhase::ProbeBwDown);
      self.cycle_stamp = now;
    }
    let floor = core.cfg.min_cwnd.max(1);
    let base = core.cwnd.min(self.inflight_lo);
    let trimmed = mul_div(base, ECN_BETA_PPM, 1_000_000).max(floor);
    self.inflight_lo = trimmed;
    core.cwnd = trimmed;
    core.clamp_cwnd();
    self.bound_cwnd(core);
    self.update_pacing(core);
  }
}
