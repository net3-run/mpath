use std::{
  borrow::Borrow,
  time::{Duration, Instant},
};

use mpath_cc::{
  AckSample, CongestionConfig, CongestionMode, CongestionSnapshot, CongestionState, CoreState,
  HighspeedTuning, LossSample, MSS_BYTE, deadline, impl_cc_algorithm, impl_core_accessor, micro,
  mul_div, mul_dur,
};

mod filter;

use filter::{BASE_SLOT, DelayFilter};

/// Probe span after a long ACK silence: drain briefly, re-measure, restore.
const PROBE_SPAN: Duration = Duration::from_millis(200);
/// LEDBAT keeps batches small so it reacts before a queue builds up.
const BURST_BYTE_MAX: u32 = 8 * 1024;
/// Adaptive gain ceiling from LEDBAT++: at most 1/16 MSS growth steps on
/// low-RTT paths so the linear controller does not oscillate.
const GAIN_CAP: u64 = 16;
/// Multiplicative decrease factor on loss and severe overshoot (0.6x).
const LOSS_DECAY_NUM: u64 = 3;
const LOSS_DECAY_DEN: u64 = 5;
const MIN_COOLDOWN: Duration = Duration::from_millis(10);
/// Modified slow start exits early once queuing reaches 3/4 of the target.
const SLOW_START_EXIT_NUM: u64 = 3;
const SLOW_START_EXIT_DEN: u64 = 4;
/// A slowdown drains for this long before the saved window returns.
const SLOWDOWN_SPAN: Duration = Duration::from_millis(200);
/// Periodic slowdown rhythm: runtime >= max(2 * INITIAL_SLOWDOWN, 60s).
const INITIAL_SLOWDOWN: Duration = Duration::from_secs(30);
const SLOWDOWN_MIN: Duration = Duration::from_secs(60);

/// RFC 6817 LEDBAT controller with LEDBAT++ refinements: true OWD when the
/// caller supplies it, a 10 minute baseline ring with a 4 sample current
/// filter, half-rate modified slow start exiting at 3/4 target, adaptive
/// gain, multiplicative decrease, and a periodic slowdown that drains the
/// queue and re-measures the real baseline.
#[derive(Clone, Debug)]
pub struct Smooth {
  core: CoreState,
  filter: DelayFilter,
  /// Last computed queuing delay, reported through the snapshot.
  queue_delay: Duration,
  /// Active periodic slowdown (drain probe) deadline.
  slowdown_until: Option<Instant>,
  /// Start of the previous slowdown or of the connection.
  slowdown_stamp: Instant,
  /// Active baseline re-measure probe deadline after an ACK silence.
  probe_until: Option<Instant>,
  prior_cwnd: u64,
  loss_until: Option<Instant>,
}

impl Smooth {
  #[must_use]
  pub fn new(cfg: CongestionConfig, now: Instant) -> Self {
    let mut core = CoreState::new(cfg, now, CongestionState::SlowStart);
    core.set_burst_cap(BURST_BYTE_MAX);
    Self {
      core,
      filter: DelayFilter::new(now),
      queue_delay: Duration::ZERO,
      slowdown_until: None,
      slowdown_stamp: now,
      probe_until: None,
      prior_cwnd: 0,
      loss_until: None,
    }
  }

  pub fn from_core(mut core: CoreState, now: Instant) -> Self {
    core.state = CongestionState::CongestionAvoidance;
    core.set_burst_cap(BURST_BYTE_MAX);
    Self {
      core,
      filter: DelayFilter::new(now),
      queue_delay: Duration::ZERO,
      slowdown_until: None,
      slowdown_stamp: now,
      probe_until: None,
      prior_cwnd: 0,
      loss_until: None,
    }
  }

  /// Delay-based ACK path. True one-way delay is preferred when supplied;
  /// otherwise the clean RTT minus the peer-reported ACK delay stands in.
  pub fn on_ack_with(
    &mut self,
    sample: impl Borrow<AckSample>,
    owd: Option<Duration>,
    _app_limited: bool,
  ) {
    let sample = sample.borrow();
    let now = sample.now;
    self.core.note_ack(sample);
    // The probe verdict must use the pre-sample stamp, so a sample that
    // arrives after a long silence still counts as a silence.
    let probing = self.check_probe(now);
    let value = owd.unwrap_or_else(|| sample.rtt.saturating_sub(sample.ack_delay));
    let (current, base) = self.filter.note(now, value);
    self.filter.sample_stamp = now;
    let queuing = current.saturating_sub(base);
    self.queue_delay = queuing;
    // The filtered baseline is the authoritative path minimum; adopting it
    // also lets a stale minimum fall back to the real RTT.
    self.core.min_rtt = Some(base);
    self.exit_slowdown(now);
    if probing {
      // While draining, hold the reduced window and keep measuring.
      self.finish();
      return;
    }
    let target = self.target_delay();
    if self.core.state == CongestionState::SlowStart {
      if queuing >= mul_dur(target, SLOW_START_EXIT_NUM, SLOW_START_EXIT_DEN) {
        // Modified slow start: never wait for loss to leave the ramp.
        self.core.state = CongestionState::CongestionAvoidance;
        self.core.ssthresh = self.core.cwnd;
      } else {
        // Half-rate growth keeps the ramp gentle for foreground traffic.
        if sample.acked_byte > 0 {
          let half = u64::from(sample.acked_byte) / 2;
          self.core.cwnd = self.core.cwnd.saturating_add(half.max(1));
        }
        self.finish();
        return;
      }
    }
    if self.slowdown_until.is_some() {
      // While draining, hold the reduced window and keep measuring.
      self.finish();
      return;
    }
    if queuing >= target {
      // Proportional decrease, at most half the window per ACK.
      let excess = micro(queuing - target);
      let span = micro(target).max(1);
      let cwnd = self.core.cwnd.max(1);
      let dec = mul_div(cwnd, excess, span).min(cwnd / 2).max(1);
      self.core.cwnd = self.core.cwnd.saturating_sub(dec);
    } else {
      // Linear increase scaled by the off-target fraction and the LEDBAT++
      // adaptive gain `1 / N`.
      let acked = u64::from(sample.acked_byte);
      if acked > 0 {
        let head = micro(target - queuing);
        let span = micro(target).max(1);
        let cwnd = self.core.cwnd.max(1);
        let unit = mul_div(MSS_BYTE, acked, cwnd);
        let gain = self.adaptive_gain(base);
        let inc = mul_div(mul_div(unit, head, span), 1, gain);
        self.core.cwnd = self.core.cwnd.saturating_add(inc.min(acked));
      }
    }
    self.maybe_slowdown(now);
    self.finish();
  }

  /// Legacy entry point without OWD or application limitation.
  #[inline]
  pub fn on_ack(&mut self, sample: impl Borrow<AckSample>) {
    self.on_ack_with(sample, None, false);
  }

  pub fn on_loss(&mut self, sample: impl Borrow<LossSample>) {
    let sample = sample.borrow();
    self.core.note_loss(sample);
    let ready = self.loss_until.is_none_or(|until| sample.now >= until);
    if !sample.persistent && !ready {
      return;
    }
    // A loss cancels an active slowdown or baseline probe so the pre-probe
    // window is never restored afterwards.
    self.slowdown_until = None;
    self.probe_until = None;
    self.prior_cwnd = 0;
    let floor = self.core.cfg.min_cwnd.max(1);
    if sample.persistent {
      self.core.cwnd = floor;
    } else {
      self.core.cwnd = (self.core.cwnd.saturating_mul(LOSS_DECAY_NUM) / LOSS_DECAY_DEN).max(floor);
    }
    self.core.ssthresh = self.core.cwnd;
    self.core.state = CongestionState::CongestionAvoidance;
    let span = self.core.srtt.max(MIN_COOLDOWN);
    self.loss_until = Some(deadline(sample.now, span));
    self.finish();
  }

  pub fn on_timeout(&mut self, now: Instant) {
    let floor = self.core.cfg.min_cwnd.max(1);
    self.core.inflight = 0;
    self.core.cwnd = floor;
    self.core.ssthresh = floor;
    self.core.state = CongestionState::CongestionAvoidance;
    self.slowdown_until = None;
    self.probe_until = None;
    self.prior_cwnd = 0;
    self.slowdown_stamp = now;
    let span = self.core.srtt.max(MIN_COOLDOWN);
    self.loss_until = Some(deadline(now, span));
    self.finish();
  }

  #[must_use]
  pub fn snapshot(&self) -> CongestionSnapshot {
    self.core.snapshot(CongestionMode::Smooth, self.queue_delay)
  }

  #[inline]
  fn finish(&mut self) {
    self.core.clamp_cwnd();
    self.core.pace_from_cwnd(self.core.cfg.pacing_gain_ppm);
  }

  /// TARGET with the RFC 6817 floor of one microsecond.
  #[inline]
  fn target_delay(&self) -> Duration {
    self
      .core
      .cfg
      .target_queue_delay
      .max(Duration::from_micros(1))
  }

  /// LEDBAT++ adaptive gain denominator: `min(16, ceil(2 * target / base))`,
  /// so a low-RTT LAN path grows at `1/16` speed and never oscillates around
  /// the target.
  fn adaptive_gain(&self, base: Duration) -> u64 {
    let span = micro(self.target_delay());
    let step = micro(base).max(1);
    let scaled = span
      .saturating_mul(2)
      .saturating_add(step.saturating_sub(1));
    GAIN_CAP.min(mul_div(scaled, 1, step))
  }

  /// A `BASE_SLOT` silence may hide a changed path: drain the window briefly
  /// to re-measure the base delay, then restore the saved window. Returns
  /// whether the controller stays in the probe after this call.
  fn check_probe(&mut self, now: Instant) -> bool {
    if let Some(until) = self.probe_until {
      if now >= until {
        let floor = self.core.cfg.min_cwnd.max(1);
        self.core.cwnd = self.prior_cwnd.max(floor);
        self.core.clamp_cwnd();
        self.probe_until = None;
        self.prior_cwnd = 0;
        self.core.state = CongestionState::CongestionAvoidance;
        self.core.pace_from_cwnd(self.core.cfg.pacing_gain_ppm);
        // The drain already served as a periodic yield, so re-arm the
        // slowdown rhythm from here instead of firing right afterwards.
        self.slowdown_stamp = now;
        return false;
      }
      return true;
    }
    if self.slowdown_until.is_none()
      && now.saturating_duration_since(self.filter.sample_stamp) >= BASE_SLOT
    {
      let floor = self.core.cfg.min_cwnd.max(1);
      if self.core.cwnd > floor {
        self.prior_cwnd = self.core.cwnd;
        self.core.cwnd = floor;
        self.core.state = CongestionState::ProbeRtt;
        self.probe_until = Some(deadline(now, PROBE_SPAN));
        self.core.pace_from_cwnd(self.core.cfg.pacing_gain_ppm);
        return true;
      }
    }
    false
  }

  /// Periodic slowdown: after `max(2 * INITIAL_SLOWDOWN, 60s)` of sustained
  /// runtime, drain to twice the floor window so the self-induced queue
  /// empties and the true baseline delay becomes visible again. The rhythm
  /// runs unconditionally: a polluted baseline shows no queuing at all,
  /// which is exactly the drift this probe corrects.
  fn maybe_slowdown(&mut self, now: Instant) {
    if self.slowdown_until.is_some() {
      return;
    }
    let rhythm = INITIAL_SLOWDOWN.saturating_mul(2).max(SLOWDOWN_MIN);
    let due = now.saturating_duration_since(self.slowdown_stamp) >= rhythm;
    if !due {
      return;
    }
    self.slowdown_stamp = now;
    let floor = self.core.cfg.min_cwnd.max(1);
    let drain_floor = floor.saturating_mul(2);
    if self.core.cwnd > drain_floor {
      self.prior_cwnd = self.core.cwnd;
      self.core.cwnd = drain_floor;
      self.core.ssthresh = self.core.cwnd;
      self.slowdown_until = Some(deadline(now, SLOWDOWN_SPAN));
    }
  }

  /// Leave the slowdown and restore the window saved when entering it.
  fn exit_slowdown(&mut self, now: Instant) {
    if let Some(until) = self.slowdown_until
      && now >= until
    {
      let floor = self.core.cfg.min_cwnd.max(1);
      self.core.cwnd = self.prior_cwnd.max(floor);
      self.core.clamp_cwnd();
      self.slowdown_until = None;
      self.prior_cwnd = 0;
    }
  }
}

impl Smooth {
  impl_core_accessor!(HighspeedTuning);
}

impl_cc_algorithm!(Smooth);
