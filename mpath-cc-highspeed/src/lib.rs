use std::{
  borrow::Borrow,
  time::{Duration, Instant},
};

use mpath_cc::{
  AckSample, CongestionConfig, CongestionMode, CongestionSnapshot, CongestionState, CoreState,
  HighspeedTuning, LossSample, WindowedMax, impl_cc_algorithm, impl_core_accessor, micro,
};

mod filter;
mod probe;
mod window;

use filter::{BW_WIN, ExtraAcked, HsPhase, VIVACE_GRAD_THRESH_PPM, VIVACE_QUEUE_FLOOR};

/// Aspera FASP-style rate-decoupled controller with a BBRv3 model.
///
/// Delivery rate and the 10s minimum RTT drive a windowed bandwidth model;
/// single packet losses are repaired by selective retransmission and never
/// cut the window. Only persistent loss above the tuned threshold, held for
/// consecutive full rounds, backs `inflight_hi` down by `beta` (0.75~0.85x).
#[derive(Clone, Debug)]
pub struct Highspeed {
  core: CoreState,
  phase: HsPhase,
  /// Model bandwidth: max over the recent delivery samples.
  bw: u64,
  bw_win: WindowedMax<BW_WIN>,
  /// Bandwidth at the last startup growth checkpoint.
  full_bw: u64,
  full_bw_step: u8,
  round_stamp: Instant,
  round_start: bool,
  /// Minimum RTT observed inside the current `MIN_RTT_WINDOW`.
  rtt_win: Duration,
  rtt_win_stamp: Instant,
  /// Stamp of the minimum the model currently assumes.
  rtt_stamp: Instant,
  /// ACK aggregation overshoot compensating bunched or delayed ACKs.
  extra: ExtraAcked,
  /// Long-term inflight ceiling; `u64::MAX` until loss or startup bounds it.
  inflight_hi: u64,
  /// Short-term inflight bound; `u64::MAX` while the path looks clean.
  inflight_lo: u64,
  /// BBRv3 inflight_hi slope: acked bytes still needed for one MSS raise.
  probe_up_cnt: u64,
  /// Acked bytes accumulated toward the next `probe_up_cnt` quota.
  probe_up_byte: u64,
  /// Slope doubling exponent of the current probe series.
  probe_up_step: u8,
  lo_stamp: Instant,
  cycle_stamp: Instant,
  probe_rtt_until: Option<Instant>,
  prior_cwnd: u64,
  last_delivered: u64,
  last_delivered_time: Option<Instant>,
  /// Consecutive rounds whose persistent loss stayed over the threshold.
  loss_streak: u8,
  loss_round_stamp: Instant,
  /// Previous round's smoothed RTT (us) for Vivace queue gradient calculation.
  prev_round_srtt_us: u64,
  /// Previous round's loss rate (ppm) for STORM loss-slope monitoring.
  prev_round_loss_ppm: u32,
  /// Repeat-loss count (`reinject > 0`) observed inside the current round.
  repeat_loss_cnt: u32,
  /// Signed SRTT change across the last completed round in ppm of `min_rtt`.
  queue_grad_ppm: i32,
  /// Signed loss-rate change across the last completed round in ppm.
  loss_delta_ppm: i32,
  /// Rolling interval for sustained policer delivery rate measurement.
  lt_interval_start: Option<Instant>,
  lt_interval_base: u64,
  /// Previous completed half-window retained for the sliding delivery sample.
  lt_prev_start: Option<Instant>,
  lt_prev_base: u64,
  lt_last_delivered: u64,
  lt_sustained_bw: u64,
  /// Self-verifying long-term policer ceiling state.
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
}

impl Highspeed {
  #[must_use]
  pub fn new(cfg: CongestionConfig, now: Instant) -> Self {
    Self::with_tuning(cfg, cfg.tuning, now)
  }

  /// Fresh controller with explicit highspeed tuning for lossy long fat pipes.
  #[must_use]
  pub fn with_tuning(cfg: CongestionConfig, tuning: HighspeedTuning, now: Instant) -> Self {
    let mut core = CoreState::new(cfg, now, CongestionState::SlowStart);
    core.tuning = tuning.sanitized();
    Self {
      core,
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
    }
  }

  /// Build from inherited state without resetting the window, RTT or pacing.
  pub fn from_core(mut core: CoreState, now: Instant) -> Self {
    let bw = core.pacing_rate;
    let prev_round_srtt_us = micro(core.srtt);
    let prev_round_loss_ppm = core.loss_ppm;
    core.set_burst_cap(core.cfg.burst_byte_max);
    core.restart_pacing(now);
    let mut controller = Self {
      core,
      phase: HsPhase::ProbeBwDown,
      bw,
      bw_win: WindowedMax::filled(bw, now),
      full_bw: bw,
      full_bw_step: 0,
      round_stamp: now,
      round_start: false,
      rtt_win: core.min_rtt(),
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
      prev_round_srtt_us,
      prev_round_loss_ppm,
      repeat_loss_cnt: 0,
      queue_grad_ppm: 0,
      loss_delta_ppm: 0,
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
    };
    let phase = match controller.core.state {
      CongestionState::SlowStart => HsPhase::Startup,
      _ => HsPhase::ProbeBwDown,
    };
    controller.set_phase(phase);
    controller
  }

  /// Rate-decoupled ACK path. `owd` is reserved for delay-based modes;
  /// `app_limited` marks samples taken while idle or application starved so
  /// they never deflate the bandwidth model nor inflate aggregation credit.
  pub fn on_ack_with(
    &mut self,
    sample: impl Borrow<AckSample>,
    _owd: Option<Duration>,
    app_limited: bool,
  ) {
    let sample = sample.borrow();
    let now = sample.now;
    self.core.note_ack(sample);
    self.advance_round(now);
    self.check_probe_rtt(now);
    self.update_min_rtt(now, sample.rtt);
    self.update_bw(sample, app_limited);
    self.update_lt_sampler(sample, app_limited);
    self.update_extra(sample, app_limited);
    self.check_startup(now, app_limited);
    self.check_drain(now);
    self.update_probe_bw(now, u64::from(sample.acked_byte), app_limited);
    self.grow_window(sample);
    if self.round_start {
      if self.lt_is_locked {
        self.verify_lt_lock(now);
      } else {
        self.maybe_lock_policer(now);
      }
      self.maybe_trim_ladr_vivace(now);
      self.repeat_loss_cnt = 0;
    }
    self.core.clamp_cwnd();
    self.bound_cwnd();
    self.update_pacing();
  }

  /// Legacy entry point: no OWD, no application limitation.
  #[inline]
  pub fn on_ack(&mut self, sample: impl Borrow<AckSample>) {
    self.on_ack_with(sample, None, false);
  }

  #[inline]
  pub fn on_loss(&mut self, sample: impl Borrow<LossSample>) {
    self.on_loss_detail(sample, false);
  }

  /// Loss path tracking repeat-loss bursts (`>=2`-retrans per LADR) in
  /// addition to persistent multi-round saturation backoff.
  pub fn on_loss_detail(&mut self, sample: impl Borrow<LossSample>, repeat_loss: bool) {
    let sample = sample.borrow();
    let now = sample.now;
    self.core.note_loss(sample);
    if self.lt_is_locked && !sample.persistent {
      self.lt_lock_lost = self
        .lt_lock_lost
        .saturating_add(u64::from(sample.lost_byte));
    }
    if !sample.persistent {
      self.maybe_lock_policer(now);
    }
    if repeat_loss {
      self.repeat_loss_cnt = self.repeat_loss_cnt.saturating_add(1);
    }
    // Any loss burst cancels a running ProbeRtt so the pre-probe window is
    // never restored from a stale snapshot.
    if self.phase == HsPhase::ProbeRtt {
      self.abort_probe_rtt(now);
    }
    let min_rtt = self.core.min_rtt();
    let q_delay = self.core.queue_delay();
    let queue_spike = !min_rtt.is_zero()
      && q_delay >= VIVACE_QUEUE_FLOOR
      && q_delay > min_rtt / 3
      && self.queue_grad_ppm > VIVACE_GRAD_THRESH_PPM;
    let congestion_coupled = sample.persistent || (self.phase != HsPhase::Startup && queue_spike);
    if !congestion_coupled {
      self.maybe_trim_ladr_vivace(now);
      self.core.clamp_cwnd();
      self.bound_cwnd();
      return;
    }
    self.tighten_inflight_lo(now);
    self.advance_loss_round(now);
    let tuning = self.core.tuning;
    if self.loss_streak >= tuning.loss_round_streak_min
      && self.core.loss_ppm >= tuning.loss_thresh_ppm
    {
      self.back_down_inflight_hi(now);
    }
    self.core.clamp_cwnd();
    self.bound_cwnd();
    self.update_pacing();
  }

  /// Retransmission timeout: drop the flight and re-probe from the floor.
  pub fn on_timeout(&mut self, now: Instant) {
    let floor = self.core.cfg.min_cwnd.max(1);
    self.core.inflight = 0;
    self.core.cwnd = floor;
    self.core.ssthresh = floor;
    self.inflight_lo = u64::MAX;
    self.probe_up_cnt = 0;
    self.probe_up_byte = 0;
    self.probe_up_step = 0;
    self.prior_cwnd = 0;
    self.probe_rtt_until = None;
    self.set_phase(HsPhase::ProbeBwDown);
    self.cycle_stamp = now;
    self.bw_win.reset_stamp(now);
    self.round_stamp = now;
    self.loss_round_stamp = now;
    self.loss_streak = 0;
    self.last_delivered = 0;
    self.last_delivered_time = None;
    self.prev_round_srtt_us = micro(self.core.srtt);
    self.prev_round_loss_ppm = self.core.loss_ppm;
    self.repeat_loss_cnt = 0;
    self.queue_grad_ppm = 0;
    self.loss_delta_ppm = 0;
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
    self.extra.reset();
    self.core.restart_pacing(now);
    self.update_pacing();
  }

  #[must_use]
  pub fn snapshot(&self) -> CongestionSnapshot {
    self
      .core
      .snapshot(CongestionMode::Highspeed, self.core.queue_delay())
  }
}

impl Highspeed {
  impl_core_accessor!(HighspeedTuning);
}

impl_cc_algorithm!(Highspeed, detail);
