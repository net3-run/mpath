use std::{
  borrow::Borrow,
  time::{Duration, Instant},
};

use crate::{
  AckSample, CongestionConfig, CongestionMode, CongestionSnapshot, CongestionState, CoreState,
  HighspeedTuning, LossSample, RateSample, SendDecision, config::gain_ppm_sane,
};

mod balanced;
mod highspeed;
mod smooth;

use balanced::BalancedState;
use highspeed::HighspeedState;
use smooth::SmoothState;

pub(super) const ECN_BETA_PPM: u64 = 850_000;
pub(super) const UNSET_US: u64 = u64::MAX;

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)] // Inline state avoids a per-path heap allocation.
enum AlgoState {
  Highspeed(HighspeedState),
  Smooth(SmoothState),
  Balanced(BalancedState),
  Fixed,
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

/// Congestion controller of one logical path with [`CoreState`] hoisted above
/// the strategy enum so `cwnd`, `inflight`, `decision`, and `pacing_rate` hit
/// `self.core` directly without enum matching.
#[derive(Clone, Debug)]
pub struct Congestion {
  core: CoreState,
  algo: AlgoState,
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
    mut cfg: CongestionConfig,
    tuning: HighspeedTuning,
    now: Instant,
  ) -> Self {
    if mode != CongestionMode::Fixed {
      cfg.pacing_gain_ppm = gain_ppm_sane(cfg.pacing_gain_ppm);
    }
    let mut core = CoreState::new(
      cfg,
      now,
      match mode {
        CongestionMode::Fixed => CongestionState::Fixed,
        _ => CongestionState::SlowStart,
      },
    );
    core.tuning = tuning.sanitized();
    let algo = match mode {
      CongestionMode::Highspeed => AlgoState::Highspeed(HighspeedState::new(&mut core, now)),
      CongestionMode::Smooth => AlgoState::Smooth(SmoothState::new(&mut core, now)),
      CongestionMode::Balanced => AlgoState::Balanced(BalancedState::new()),
      CongestionMode::Fixed => {
        core.set_pacing_rate(u64::from(core.cfg.pacing_gain_ppm).max(1));
        AlgoState::Fixed
      }
    };
    Self { core, algo }
  }

  /// Rebuilds a controller in `mode` while preserving inherited [`CoreState`].
  #[must_use]
  pub fn from_core(mode: CongestionMode, mut core: CoreState, now: Instant) -> Self {
    if mode != CongestionMode::Fixed {
      core.cfg.pacing_gain_ppm = gain_ppm_sane(core.cfg.pacing_gain_ppm);
    }
    let algo = match mode {
      CongestionMode::Highspeed => AlgoState::Highspeed(HighspeedState::from_core(&mut core, now)),
      CongestionMode::Smooth => AlgoState::Smooth(SmoothState::from_core(&mut core, now)),
      CongestionMode::Balanced => AlgoState::Balanced(BalancedState::from_core(&mut core, now)),
      CongestionMode::Fixed => {
        core.state = CongestionState::Fixed;
        core.set_burst_cap(core.cfg.burst_byte_max);
        core.set_pacing_rate(u64::from(core.cfg.pacing_gain_ppm).max(1));
        core.restart_pacing(now);
        AlgoState::Fixed
      }
    };
    Self { core, algo }
  }

  /// Fresh controller with the default mode.
  #[must_use]
  pub fn with_default(cfg: CongestionConfig, now: Instant) -> Self {
    Self::new(CongestionMode::default(), cfg, now)
  }

  #[must_use]
  #[inline]
  pub const fn mode(&self) -> CongestionMode {
    match self.algo {
      AlgoState::Highspeed(_) => CongestionMode::Highspeed,
      AlgoState::Smooth(_) => CongestionMode::Smooth,
      AlgoState::Balanced(_) => CongestionMode::Balanced,
      AlgoState::Fixed => CongestionMode::Fixed,
    }
  }

  /// Replace the highspeed tuning knobs of the active controller in place.
  #[inline]
  pub fn set_tuning(&mut self, tuning: HighspeedTuning) {
    self.core.tuning = tuning.sanitized();
  }

  #[must_use]
  #[inline]
  pub const fn tuning(&self) -> HighspeedTuning {
    self.core.tuning
  }

  #[must_use]
  #[inline]
  pub const fn cfg(&self) -> CongestionConfig {
    self.core.cfg
  }

  #[inline]
  pub fn on_ack(&mut self, sample: impl Borrow<AckSample>) {
    self.on_ack_with(sample, None, false);
  }

  /// ACK path with optional peer OWD and the application limitation flag.
  #[inline]
  pub fn on_ack_with(
    &mut self,
    sample: impl Borrow<AckSample>,
    owd: Option<Duration>,
    app_limited: bool,
  ) {
    self.on_ack_rate(sample, None, owd, app_limited);
  }

  /// ACK path with an exact [`RateSample`] from [`crate::DeliveryRateEstimator`].
  #[inline]
  pub fn on_ack_rate(
    &mut self,
    sample: impl Borrow<AckSample>,
    rate: Option<RateSample>,
    owd: Option<Duration>,
    app_limited: bool,
  ) {
    let sample = sample.borrow();
    match &mut self.algo {
      AlgoState::Highspeed(algo) => {
        algo.on_ack_rate(&mut self.core, sample, rate, owd, app_limited)
      }
      AlgoState::Smooth(algo) => algo.on_ack_with(&mut self.core, sample, owd, app_limited),
      AlgoState::Balanced(algo) => algo.on_ack_with(&mut self.core, sample, owd, app_limited),
      AlgoState::Fixed => {
        self.core.note_ack(sample);
      }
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
    let sample = sample.borrow();
    match &mut self.algo {
      AlgoState::Highspeed(algo) => algo.on_loss_detail(&mut self.core, sample, repeat_loss),
      AlgoState::Smooth(algo) => algo.on_loss(&mut self.core, sample),
      AlgoState::Balanced(algo) => algo.on_loss(&mut self.core, sample),
      AlgoState::Fixed => self.core.note_loss(sample),
    }
  }

  #[inline]
  pub fn on_timeout(&mut self, now: Instant) {
    match &mut self.algo {
      AlgoState::Highspeed(algo) => algo.on_timeout(&mut self.core, now),
      AlgoState::Smooth(algo) => algo.on_timeout(&mut self.core, now),
      AlgoState::Balanced(algo) => algo.on_timeout(&mut self.core, now),
      AlgoState::Fixed => self.core.inflight = 0,
    }
  }

  /// Gentle ECN-CE multiplicative backoff (0.85x, 1-RTT cooldown) without
  /// inflating loss counters.
  #[inline]
  pub fn on_ecn_ce(&mut self, now: Instant) {
    match &mut self.algo {
      AlgoState::Highspeed(algo) => algo.on_ecn_ce(&mut self.core, now),
      AlgoState::Smooth(algo) => algo.on_ecn_ce(&mut self.core, now),
      AlgoState::Balanced(algo) => algo.on_ecn_ce(&mut self.core, now),
      AlgoState::Fixed => {}
    }
  }

  /// Applies a batch of newly reported CE marks. Congestion controllers
  /// already rate-limit their reaction to one reduction per RTT, so a burst
  /// of marks in one ACK collapses into that single backoff step.
  #[inline]
  pub fn on_ecn_ce_cnt(&mut self, now: Instant, cnt: u64) {
    if cnt > 0 {
      self.on_ecn_ce(now);
    }
  }

  /// Reverses spurious loss byte accounting after a late ACK confirms reordering.
  #[inline]
  pub fn refund_spurious_loss(&mut self, byte: u32) {
    self.core.refund_spurious_loss(byte);
  }

  #[inline]
  pub fn on_sent(&mut self, byte: u64) {
    self.core.on_sent(byte);
  }

  #[inline]
  pub fn on_sent_at(&mut self, byte: u64, now: Instant) {
    self.core.on_sent_at(byte, now);
  }

  /// Advances pacing debt for overhead that never enters the flight table.
  #[inline]
  pub fn on_overhead_at(&mut self, byte: u64, now: Instant) {
    self.core.on_overhead_at(byte, now);
  }

  #[must_use]
  #[inline]
  pub fn decision(&self, now: Instant) -> SendDecision {
    self.core.decision(now)
  }

  #[must_use]
  #[inline]
  pub fn snapshot(&self) -> CongestionSnapshot {
    let queue_delay = match &self.algo {
      AlgoState::Smooth(algo) => algo.queue_delay(),
      _ => self.core.queue_delay(),
    };
    self.core.snapshot(self.mode(), queue_delay)
  }

  #[must_use]
  #[inline]
  pub const fn cwnd(&self) -> u64 {
    self.core.cwnd
  }

  #[must_use]
  #[inline]
  pub const fn ssthresh(&self) -> u64 {
    self.core.ssthresh
  }

  #[must_use]
  #[inline]
  pub const fn srtt(&self) -> Duration {
    self.core.srtt
  }

  #[must_use]
  #[inline]
  pub fn min_rtt(&self) -> Duration {
    self.core.min_rtt()
  }

  #[must_use]
  #[inline]
  pub const fn inflight(&self) -> u64 {
    self.core.inflight
  }

  #[must_use]
  #[inline]
  pub const fn pacing_rate(&self) -> u64 {
    self.core.pacing_rate
  }

  #[must_use]
  #[inline]
  pub const fn state(&self) -> CongestionState {
    self.core.state
  }

  #[must_use]
  #[inline]
  pub const fn loss_ppm(&self) -> u32 {
    self.core.loss_ppm
  }

  #[must_use]
  #[inline]
  pub fn pto(&self) -> Duration {
    self.core.pto()
  }

  #[must_use]
  #[inline]
  pub fn pacing_wait_for(&self, byte: u64, now: Instant) -> Duration {
    self.core.pacing_wait_for(byte, now)
  }

  #[must_use]
  #[inline]
  pub const fn core_ref(&self) -> &CoreState {
    &self.core
  }

  #[must_use]
  #[inline]
  pub const fn into_core(self) -> CoreState {
    self.core
  }

  /// Replace the mode in place. The new controller inherits the window,
  /// threshold, RTT minimum, flight and pacing rate of the old one.
  pub fn switch_mode(&mut self, mode: CongestionMode, now: Instant) -> SwitchEvent {
    let from = self.mode();
    if from != mode {
      self.algo = match mode {
        CongestionMode::Highspeed => {
          AlgoState::Highspeed(HighspeedState::from_core(&mut self.core, now))
        }
        CongestionMode::Smooth => AlgoState::Smooth(SmoothState::from_core(&mut self.core, now)),
        CongestionMode::Balanced => {
          AlgoState::Balanced(BalancedState::from_core(&mut self.core, now))
        }
        CongestionMode::Fixed => {
          self.core.state = CongestionState::Fixed;
          self.core.set_burst_cap(self.core.cfg.burst_byte_max);
          self
            .core
            .set_pacing_rate(u64::from(self.core.cfg.pacing_gain_ppm).max(1));
          self.core.restart_pacing(now);
          AlgoState::Fixed
        }
      };
    }
    SwitchEvent {
      from,
      to: mode,
      cwnd: self.core.cwnd,
      ssthresh: self.core.ssthresh,
      srtt: self.core.srtt,
      min_rtt: self.core.min_rtt(),
      inflight: self.core.inflight,
      pacing_rate: self.core.pacing_rate,
    }
  }
}
