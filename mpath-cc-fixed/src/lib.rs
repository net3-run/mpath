use std::{
  borrow::Borrow,
  time::{Duration, Instant},
};

use mpath_cc::{
  AckSample, CongestionConfig, CongestionMode, CongestionSnapshot, CongestionState, CoreState,
  HighspeedTuning, LossSample, impl_cc_algorithm, impl_core_accessor,
};

/// Deterministic controller with a fixed window and pacing rate.
///
/// `CongestionConfig::pacing_gain_ppm` carries the fixed rate in bytes per
/// second here rather than a gain. Losses only update statistics; the window
/// never moves, which keeps replays and restricted links reproducible.
#[derive(Clone, Debug)]
pub struct Fixed {
  core: CoreState,
}

impl Fixed {
  #[must_use]
  pub fn new(cfg: CongestionConfig, now: Instant) -> Self {
    let mut core = CoreState::new(cfg, now, CongestionState::Fixed);
    core.pacing_rate = u64::from(cfg.pacing_gain_ppm).max(1);
    Self { core }
  }

  pub fn from_core(mut core: CoreState, _now: Instant) -> Self {
    core.state = CongestionState::Fixed;
    core.set_burst_cap(core.cfg.burst_byte_max);
    Self { core }
  }

  pub fn on_ack(&mut self, sample: impl Borrow<AckSample>) {
    self.on_ack_with(sample, None, false);
  }

  /// Deterministic controller: OWD and the application limitation flag carry
  /// no signal here, so they are accepted and ignored.
  pub fn on_ack_with(
    &mut self,
    sample: impl Borrow<AckSample>,
    _owd: Option<Duration>,
    _app_limited: bool,
  ) {
    self.core.note_ack(sample.borrow());
  }

  pub fn on_loss(&mut self, sample: impl Borrow<LossSample>) {
    self.core.note_loss(sample.borrow());
  }

  pub fn on_timeout(&mut self, _now: Instant) {
    self.core.inflight = 0;
  }

  #[must_use]
  pub fn snapshot(&self) -> CongestionSnapshot {
    self
      .core
      .snapshot(CongestionMode::Fixed, self.core.queue_delay())
  }
}

impl Fixed {
  impl_core_accessor!(HighspeedTuning);
}

impl_cc_algorithm!(Fixed);
