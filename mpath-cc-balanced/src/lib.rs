use std::{
  borrow::Borrow,
  time::{Duration, Instant},
};

use mpath_cc::{
  AckSample, CongestionConfig, CongestionMode, CongestionSnapshot, CongestionState, CoreState,
  HighspeedTuning, LossSample, MSS_BYTE, deadline, impl_cc_algorithm, impl_core_accessor, mul_div,
};

/// CUBIC scaling constant. The reference formula uses segments per cubic
/// second, so converting the window to bytes scales the constant by one MSS.
const CUBIC_C: f64 = 0.4 * (MSS_BYTE as f64);
const LOSS_BETA_NUM: u64 = 1;
const LOSS_BETA_DEN: u64 = 2;
const MIN_COOLDOWN: Duration = Duration::from_millis(10);
const MIN_CURVE_SEC: f64 = 0.001;

/// CUBIC-style controller used as the default general purpose mode.
#[derive(Clone, Debug)]
pub struct Balanced {
  core: CoreState,
  epoch_start: Option<Instant>,
  epoch_cwnd: u64,
  w_max: u64,
  loss_until: Option<Instant>,
}

impl Balanced {
  #[must_use]
  pub fn new(cfg: CongestionConfig, now: Instant) -> Self {
    Self {
      core: CoreState::new(cfg, now, CongestionState::SlowStart),
      epoch_start: None,
      epoch_cwnd: 0,
      w_max: 0,
      loss_until: None,
    }
  }

  pub fn from_core(mut core: CoreState, now: Instant) -> Self {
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
      core,
      epoch_start: None,
      epoch_cwnd: core.cwnd,
      w_max,
      loss_until: Some(now),
    }
  }

  pub fn on_ack(&mut self, sample: impl Borrow<AckSample>) {
    self.on_ack_with(sample, None, false);
  }

  /// Loss-driven controller: OWD and the application limitation flag carry
  /// no signal for CUBIC, so they are accepted and ignored.
  pub fn on_ack_with(
    &mut self,
    sample: impl Borrow<AckSample>,
    _owd: Option<Duration>,
    _app_limited: bool,
  ) {
    let sample = sample.borrow();
    self.core.note_ack(sample);
    if self.core.state == CongestionState::Recovery {
      let done = self.loss_until.is_none_or(|until| sample.now >= until);
      if !done {
        self.core.clamp_cwnd();
        self.core.pace_from_cwnd(self.core.cfg.pacing_gain_ppm);
        return;
      }
      self.core.state = CongestionState::CongestionAvoidance;
      self.start_epoch(sample.now);
    }
    if self.core.state == CongestionState::SlowStart {
      self.core.cwnd = self.core.cwnd.saturating_add(u64::from(sample.acked_byte));
      if self.core.cwnd >= self.core.ssthresh {
        self.core.state = CongestionState::CongestionAvoidance;
        self.start_epoch(sample.now);
      }
    } else {
      if self.core.state != CongestionState::CongestionAvoidance {
        self.core.state = CongestionState::CongestionAvoidance;
        self.start_epoch(sample.now);
      }
      self.grow_cubic(sample);
    }
    self.core.clamp_cwnd();
    self.core.pace_from_cwnd(self.core.cfg.pacing_gain_ppm);
  }

  pub fn on_loss(&mut self, sample: impl Borrow<LossSample>) {
    let sample = sample.borrow();
    self.core.note_loss(sample);
    let ready = self.loss_until.is_none_or(|until| sample.now >= until);
    if !sample.persistent && !ready {
      return;
    }
    let floor = self.core.cfg.min_cwnd.max(1);
    let prior = self.core.cwnd;
    // Fast convergence: shrink the target faster when another flow owns the
    // larger share of the path.
    self.w_max = if prior < self.w_max {
      prior.saturating_mul(3) / 4
    } else {
      prior
    };
    self.core.ssthresh = (prior.saturating_mul(LOSS_BETA_NUM) / LOSS_BETA_DEN).max(floor);
    self.core.cwnd = self.core.ssthresh;
    self.core.state = CongestionState::Recovery;
    self.epoch_start = None;
    self.epoch_cwnd = self.core.cwnd;
    let span = self.core.srtt.max(MIN_COOLDOWN);
    self.loss_until = Some(deadline(sample.now, span));
    self.core.pace_from_cwnd(self.core.cfg.pacing_gain_ppm);
  }

  pub fn on_timeout(&mut self, now: Instant) {
    let floor = self.core.cfg.min_cwnd.max(1);
    let prior = self.core.cwnd;
    self.core.inflight = 0;
    self.core.ssthresh = (prior.saturating_mul(LOSS_BETA_NUM) / LOSS_BETA_DEN).max(floor);
    self.core.cwnd = floor;
    self.core.state = CongestionState::SlowStart;
    self.epoch_start = None;
    self.epoch_cwnd = floor;
    self.w_max = prior;
    let span = self.core.srtt.max(MIN_COOLDOWN);
    self.loss_until = Some(deadline(now, span));
    self.core.pace_from_cwnd(self.core.cfg.pacing_gain_ppm);
  }

  #[must_use]
  pub fn snapshot(&self) -> CongestionSnapshot {
    self
      .core
      .snapshot(CongestionMode::Balanced, self.core.queue_delay())
  }

  #[inline]
  fn start_epoch(&mut self, now: Instant) {
    self.epoch_start = Some(now);
    self.epoch_cwnd = self.core.cwnd;
    if self.w_max < self.core.cwnd {
      self.w_max = self.core.cwnd;
    }
  }

  fn grow_cubic(&mut self, sample: &AckSample) {
    if self.epoch_start.is_none() {
      self.start_epoch(sample.now);
    }
    let target = self.cubic_target(sample.now);
    let cwnd = self.core.cwnd.max(1);
    let acked = u64::from(sample.acked_byte);
    let inc = if target > cwnd {
      mul_div(target - cwnd, acked, cwnd)
    } else {
      mul_div(MSS_BYTE, acked, cwnd)
    };
    self.core.cwnd = self.core.cwnd.saturating_add(inc.min(acked));
  }

  fn cubic_target(&self, now: Instant) -> u64 {
    let min = self.core.cfg.min_cwnd.max(1);
    let max = self.core.cfg.max_cwnd.max(min);
    let w_max = self.w_max.max(min) as f64;
    let start = self.epoch_cwnd.max(min) as f64;
    let k = if w_max > start {
      ((w_max - start) / CUBIC_C).cbrt()
    } else {
      0.0
    };
    let srtt = self.core.srtt.as_secs_f64().max(MIN_CURVE_SEC);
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

impl Balanced {
  impl_core_accessor!(HighspeedTuning);
}

impl_cc_algorithm!(Balanced);
