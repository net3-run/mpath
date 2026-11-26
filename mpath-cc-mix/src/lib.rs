use std::{
  borrow::Borrow,
  time::{Duration, Instant},
};

use mpath_cc::{
  AckSample, CcAlgorithm, CongestionConfig, CongestionMode, CongestionSnapshot, CongestionState,
  CoreState, HighspeedTuning, LossSample, SendDecision,
};
use mpath_cc_balanced::Balanced;
use mpath_cc_fixed::Fixed;
use mpath_cc_highspeed::Highspeed;
use mpath_cc_smooth::Smooth;

/// Congestion controller of one logical path, dispatched by `match` so the hot
/// path has no virtual call and no allocation.
#[derive(Clone, Debug)]
pub enum Congestion {
  Highspeed(Highspeed),
  Smooth(Smooth),
  Balanced(Balanced),
  Fixed(Fixed),
}

/// One in-place mode switch, including the state carried into the new mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SwitchEvent {
  pub from: CongestionMode,
  pub to: CongestionMode,
  pub cwnd: u64,
  pub ssthresh: u64,
  pub srtt: Duration,
  pub min_rtt: Duration,
  pub inflight: u64,
  pub pacing_rate: u64,
}

impl Congestion {
  #[must_use]
  pub fn new(mode: CongestionMode, cfg: CongestionConfig, now: Instant) -> Self {
    Self::new_with_tuning(mode, cfg, cfg.tuning, now)
  }

  /// Fresh controller with explicit highspeed tuning; the other modes store
  /// the tuning so a later switch to `CongestionMode::Highspeed` inherits it.
  #[must_use]
  pub fn new_with_tuning(
    mode: CongestionMode,
    cfg: CongestionConfig,
    tuning: HighspeedTuning,
    now: Instant,
  ) -> Self {
    let mut controller = match mode {
      CongestionMode::Highspeed => Self::Highspeed(Highspeed::with_tuning(cfg, tuning, now)),
      CongestionMode::Smooth => Self::Smooth(Smooth::new(cfg, now)),
      CongestionMode::Balanced => Self::Balanced(Balanced::new(cfg, now)),
      CongestionMode::Fixed => Self::Fixed(Fixed::new(cfg, now)),
    };
    if !matches!(controller, Self::Highspeed(_)) {
      controller.set_tuning(tuning);
    }
    controller
  }

  /// Fresh controller with the default mode.
  #[must_use]
  pub fn with_default(cfg: CongestionConfig, now: Instant) -> Self {
    Self::new(CongestionMode::default(), cfg, now)
  }

  #[must_use]
  #[inline]
  pub fn mode(&self) -> CongestionMode {
    match self {
      Self::Highspeed(_) => CongestionMode::Highspeed,
      Self::Smooth(_) => CongestionMode::Smooth,
      Self::Balanced(_) => CongestionMode::Balanced,
      Self::Fixed(_) => CongestionMode::Fixed,
    }
  }

  /// Replace the highspeed tuning knobs of the active controller in place.
  #[inline]
  pub fn set_tuning(&mut self, tuning: HighspeedTuning) {
    match self {
      Self::Highspeed(controller) => controller.set_tuning(tuning),
      Self::Smooth(controller) => controller.set_tuning(tuning),
      Self::Balanced(controller) => controller.set_tuning(tuning),
      Self::Fixed(controller) => controller.set_tuning(tuning),
    }
  }

  #[inline]
  pub fn on_ack(&mut self, sample: impl Borrow<AckSample>) {
    self.on_ack_with(sample, None, false);
  }

  /// ACK path with the optional peer OWD and the application limitation flag.
  /// Delay-based modes consume `owd`; the highspeed mode consumes
  /// `app_limited` to shield its bandwidth model from idle periods.
  #[inline]
  pub fn on_ack_with(
    &mut self,
    sample: impl Borrow<AckSample>,
    owd: Option<Duration>,
    app_limited: bool,
  ) {
    match self {
      Self::Highspeed(controller) => controller.on_ack_with(sample, owd, app_limited),
      Self::Smooth(controller) => controller.on_ack_with(sample, owd, app_limited),
      Self::Balanced(controller) => controller.on_ack_with(sample, owd, app_limited),
      Self::Fixed(controller) => controller.on_ack_with(sample, owd, app_limited),
    }
  }

  #[inline]
  pub fn on_loss(&mut self, sample: impl Borrow<LossSample>) {
    self.on_loss_detail(sample, false);
  }

  /// Loss notification carrying whether the lost packet was already a
  /// retransmission (`repeat_loss == true`, LADR `>=2`-retrans signal).
  #[inline]
  pub fn on_loss_detail(&mut self, sample: impl Borrow<LossSample>, repeat_loss: bool) {
    match self {
      Self::Highspeed(controller) => controller.on_loss_detail(sample, repeat_loss),
      Self::Smooth(controller) => controller.on_loss(sample),
      Self::Balanced(controller) => controller.on_loss(sample),
      Self::Fixed(controller) => controller.on_loss(sample),
    }
  }

  #[inline]
  pub fn on_timeout(&mut self, now: Instant) {
    match self {
      Self::Highspeed(controller) => controller.on_timeout(now),
      Self::Smooth(controller) => controller.on_timeout(now),
      Self::Balanced(controller) => controller.on_timeout(now),
      Self::Fixed(controller) => controller.on_timeout(now),
    }
  }

  #[inline]
  pub fn on_sent(&mut self, byte: u64) {
    match self {
      Self::Highspeed(controller) => controller.on_sent(byte),
      Self::Smooth(controller) => controller.on_sent(byte),
      Self::Balanced(controller) => controller.on_sent(byte),
      Self::Fixed(controller) => controller.on_sent(byte),
    }
  }

  #[inline]
  pub fn on_sent_at(&mut self, byte: u64, now: Instant) {
    match self {
      Self::Highspeed(controller) => controller.on_sent_at(byte, now),
      Self::Smooth(controller) => controller.on_sent_at(byte, now),
      Self::Balanced(controller) => controller.on_sent_at(byte, now),
      Self::Fixed(controller) => controller.on_sent_at(byte, now),
    }
  }

  #[must_use]
  #[inline]
  pub fn decision(&self, now: Instant) -> SendDecision {
    match self {
      Self::Highspeed(controller) => controller.decision(now),
      Self::Smooth(controller) => controller.decision(now),
      Self::Balanced(controller) => controller.decision(now),
      Self::Fixed(controller) => controller.decision(now),
    }
  }

  #[must_use]
  #[inline]
  pub fn snapshot(&self) -> CongestionSnapshot {
    match self {
      Self::Highspeed(controller) => controller.snapshot(),
      Self::Smooth(controller) => controller.snapshot(),
      Self::Balanced(controller) => controller.snapshot(),
      Self::Fixed(controller) => controller.snapshot(),
    }
  }

  #[must_use]
  #[inline]
  pub fn cwnd(&self) -> u64 {
    self.core_ref().cwnd
  }

  #[must_use]
  #[inline]
  pub fn ssthresh(&self) -> u64 {
    self.core_ref().ssthresh
  }

  #[must_use]
  #[inline]
  pub fn srtt(&self) -> Duration {
    self.core_ref().srtt
  }

  #[must_use]
  #[inline]
  pub fn min_rtt(&self) -> Duration {
    self.core_ref().min_rtt()
  }

  #[must_use]
  #[inline]
  pub fn inflight(&self) -> u64 {
    self.core_ref().inflight
  }

  #[must_use]
  #[inline]
  pub fn pacing_rate(&self) -> u64 {
    self.core_ref().pacing_rate
  }

  #[must_use]
  #[inline]
  pub fn state(&self) -> CongestionState {
    self.core_ref().state
  }

  #[must_use]
  #[inline]
  pub fn pto(&self) -> Duration {
    self.core_ref().pto()
  }

  /// Time until the pacing token bucket holds at least `byte` bytes (capped at
  /// `bucket_cap()`), independent of cwnd room.
  #[must_use]
  #[inline]
  pub fn pacing_wait_for(&self, byte: u64, now: Instant) -> Duration {
    self.core_ref().pacing_wait_for(byte, now)
  }

  /// Replace the mode in place. The new controller inherits the window,
  /// threshold, RTT minimum, flight and pacing rate of the old one.
  pub fn switch_mode(&mut self, mode: CongestionMode, now: Instant) -> SwitchEvent {
    let from = self.mode();
    if from != mode {
      let core = *self.core_ref();
      *self = match mode {
        CongestionMode::Highspeed => Self::Highspeed(Highspeed::from_core(core, now)),
        CongestionMode::Smooth => Self::Smooth(Smooth::from_core(core, now)),
        CongestionMode::Balanced => Self::Balanced(Balanced::from_core(core, now)),
        CongestionMode::Fixed => Self::Fixed(Fixed::from_core(core, now)),
      };
    }
    let core = self.core_ref();
    SwitchEvent {
      from,
      to: mode,
      cwnd: core.cwnd,
      ssthresh: core.ssthresh,
      srtt: core.srtt,
      min_rtt: core.min_rtt(),
      inflight: core.inflight,
      pacing_rate: core.pacing_rate,
    }
  }

  #[inline]
  fn core_ref(&self) -> &CoreState {
    match self {
      Self::Highspeed(controller) => controller.core_ref(),
      Self::Smooth(controller) => controller.core_ref(),
      Self::Balanced(controller) => controller.core_ref(),
      Self::Fixed(controller) => controller.core_ref(),
    }
  }
}

impl CcAlgorithm for Congestion {
  #[inline]
  fn on_sent(&mut self, byte: u64) {
    Self::on_sent(self, byte);
  }

  #[inline]
  fn on_sent_at(&mut self, byte: u64, now: Instant) {
    Self::on_sent_at(self, byte, now);
  }

  #[inline]
  fn on_ack_with(&mut self, sample: &AckSample, owd: Option<Duration>, app_limited: bool) {
    Self::on_ack_with(self, sample, owd, app_limited);
  }

  #[inline]
  fn on_loss(&mut self, sample: &LossSample) {
    Self::on_loss(self, sample);
  }

  #[inline]
  fn on_loss_detail(&mut self, sample: &LossSample, repeat_loss: bool) {
    Self::on_loss_detail(self, sample, repeat_loss);
  }

  #[inline]
  fn on_timeout(&mut self, now: Instant) {
    Self::on_timeout(self, now);
  }

  #[inline]
  fn decision(&self, now: Instant) -> SendDecision {
    Self::decision(self, now)
  }

  #[inline]
  fn pto(&self) -> Duration {
    Self::pto(self)
  }

  #[inline]
  fn snapshot(&self) -> CongestionSnapshot {
    Self::snapshot(self)
  }
}
