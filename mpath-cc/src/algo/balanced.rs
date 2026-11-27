use std::time::{Duration, Instant};

use super::ECN_BETA_PPM;
use crate::{AckSample, CongestionState, CoreState, LossSample, MSS_BYTE, deadline, mul_div};

/// CUBIC scaling constant: converts segment-based `0.4` into byte units.
const CUBIC_C: f64 = 0.4 * (MSS_BYTE as f64);
const LOSS_BETA_NUM: u64 = 1;
const LOSS_BETA_DEN: u64 = 2;
const MIN_COOLDOWN: Duration = Duration::from_millis(10);
const MIN_CURVE_SEC: f64 = 0.001;

/// CUBIC-style controller state.
#[derive(Clone, Debug)]
pub(crate) struct BalancedState {
  epoch_start: Option<Instant>,
  epoch_cwnd: u64,
  w_max: u64,
  loss_until: Option<Instant>,
}

impl BalancedState {
  #[must_use]
  pub(crate) const fn new() -> Self {
    Self {
      epoch_start: None,
      epoch_cwnd: 0,
      w_max: 0,
      loss_until: None,
    }
  }

  pub(crate) fn from_core(core: &mut CoreState, now: Instant) -> Self {
    core.state = match core.state {
      CongestionState::SlowStart => CongestionState::SlowStart,
      CongestionState::Recovery => CongestionState::Recovery,
      _ => CongestionState::CongestionAvoidance,
    };
    core.set_burst_cap(core.cfg.burst_byte_max);
    let w_max = if core.ssthresh == u64::MAX {
      core.cwnd
    } else {
      core.ssthresh.max(core.cwnd)
    };
    Self {
      epoch_start: None,
      epoch_cwnd: core.cwnd,
      w_max,
      loss_until: Some(now),
    }
  }

  pub(crate) fn on_ack_with(
    &mut self,
    core: &mut CoreState,
    sample: &AckSample,
    _owd: Option<Duration>,
    _app_limited: bool,
  ) {
    core.note_ack(sample);
    if core.state == CongestionState::Recovery {
      let done = self.loss_until.is_none_or(|until| sample.now >= until);
      if !done {
        core.clamp_cwnd();
        core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
        return;
      }
      core.state = CongestionState::CongestionAvoidance;
      self.start_epoch(core, sample.now);
    }
    if core.state == CongestionState::SlowStart {
      core.cwnd = core.cwnd.saturating_add(u64::from(sample.acked_byte));
      if core.cwnd >= core.ssthresh {
        core.state = CongestionState::CongestionAvoidance;
        self.start_epoch(core, sample.now);
      }
    } else {
      if core.state != CongestionState::CongestionAvoidance {
        core.state = CongestionState::CongestionAvoidance;
        self.start_epoch(core, sample.now);
      }
      self.grow_cubic(core, sample);
    }
    core.clamp_cwnd();
    core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
  }

  pub(crate) fn on_loss(&mut self, core: &mut CoreState, sample: &LossSample) {
    core.note_loss(sample);
    let ready = self.loss_until.is_none_or(|until| sample.now >= until);
    if !sample.persistent && !ready {
      return;
    }
    let floor = core.cfg.min_cwnd.max(1);
    let prior = core.cwnd;
    self.w_max = if prior < self.w_max {
      prior.saturating_mul(3) / 4
    } else {
      prior
    };
    core.ssthresh = (prior.saturating_mul(LOSS_BETA_NUM) / LOSS_BETA_DEN).max(floor);
    core.cwnd = core.ssthresh;
    core.state = CongestionState::Recovery;
    self.epoch_start = None;
    self.epoch_cwnd = core.cwnd;
    let span = core.srtt.max(MIN_COOLDOWN);
    self.loss_until = Some(deadline(sample.now, span));
    core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
  }

  pub(crate) fn on_timeout(&mut self, core: &mut CoreState, now: Instant) {
    let floor = core.cfg.min_cwnd.max(1);
    let prior = core.cwnd;
    core.inflight = 0;
    core.ssthresh = (prior.saturating_mul(LOSS_BETA_NUM) / LOSS_BETA_DEN).max(floor);
    core.cwnd = floor;
    core.state = CongestionState::SlowStart;
    self.epoch_start = None;
    self.epoch_cwnd = floor;
    self.w_max = prior;
    let span = core.srtt.max(MIN_COOLDOWN);
    self.loss_until = Some(deadline(now, span));
    core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
  }

  pub(crate) fn on_ecn_ce(&mut self, core: &mut CoreState, now: Instant) {
    if self.loss_until.is_some_and(|until| now < until) {
      return;
    }
    let floor = core.cfg.min_cwnd.max(1);
    let trimmed = mul_div(core.cwnd, ECN_BETA_PPM, 1_000_000).max(floor);
    self.w_max = core.cwnd;
    core.ssthresh = trimmed;
    core.cwnd = trimmed;
    core.state = CongestionState::Recovery;
    self.epoch_start = None;
    self.epoch_cwnd = trimmed;
    let span = core.srtt.max(MIN_COOLDOWN);
    self.loss_until = Some(deadline(now, span));
    core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
  }

  #[inline]
  fn start_epoch(&mut self, core: &CoreState, now: Instant) {
    self.epoch_start = Some(now);
    self.epoch_cwnd = core.cwnd;
    if self.w_max < core.cwnd {
      self.w_max = core.cwnd;
    }
  }

  fn grow_cubic(&mut self, core: &mut CoreState, sample: &AckSample) {
    if self.epoch_start.is_none() {
      self.start_epoch(core, sample.now);
    }
    let target = self.cubic_target(core, sample.now);
    let cwnd = core.cwnd.max(1);
    let acked = u64::from(sample.acked_byte);
    let inc = if target > cwnd {
      mul_div(target - cwnd, acked, cwnd)
    } else {
      mul_div(MSS_BYTE, acked, cwnd)
    };
    core.cwnd = core.cwnd.saturating_add(inc.min(acked));
  }

  fn cubic_target(&self, core: &CoreState, now: Instant) -> u64 {
    let min = core.cfg.min_cwnd.max(1);
    let max = core.cfg.max_cwnd.max(min);
    let w_max = self.w_max.max(min) as f64;
    let start = self.epoch_cwnd.max(min) as f64;
    let k = if w_max > start {
      ((w_max - start) / CUBIC_C).cbrt()
    } else {
      0.0
    };
    let srtt = core.srtt.as_secs_f64().max(MIN_CURVE_SEC);
    let elapsed = self
      .epoch_start
      .map_or(0.0, |at| now.saturating_duration_since(at).as_secs_f64())
      + srtt;
    let value = CUBIC_C * (elapsed - k).powi(3) + w_max;
    if value <= 0.0 {
      min
    } else {
      (value as u64).clamp(min, max)
    }
  }
}
