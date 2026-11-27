use std::time::{Duration, Instant};

use super::ECN_BETA_PPM;
use crate::{
  AckSample, CongestionState, CoreState, LossSample, MSS_BYTE, deadline, micro, mul_div, mul_dur,
};

mod filter;

use filter::{BASE_SLOT, DelayFilter};

const PROBE_SPAN: Duration = Duration::from_millis(200);
const BURST_BYTE_MAX: u32 = 8 * 1024;
const GAIN_CAP: u64 = 16;
const LOSS_DECAY_NUM: u64 = 3;
const LOSS_DECAY_DEN: u64 = 5;
const MIN_COOLDOWN: Duration = Duration::from_millis(10);
const SLOW_START_EXIT_NUM: u64 = 3;
const SLOW_START_EXIT_DEN: u64 = 4;
const SLOWDOWN_SPAN: Duration = Duration::from_millis(200);
const INITIAL_SLOWDOWN: Duration = Duration::from_secs(30);
const SLOWDOWN_MIN: Duration = Duration::from_secs(60);

/// RFC 6817 LEDBAT++ delay-gradient yielding controller state.
#[derive(Clone, Debug)]
pub(crate) struct SmoothState {
  filter: DelayFilter,
  queue_delay: Duration,
  slowdown_until: Option<Instant>,
  slowdown_stamp: Instant,
  probe_until: Option<Instant>,
  prior_cwnd: u64,
  loss_until: Option<Instant>,
}

impl SmoothState {
  #[must_use]
  pub(crate) fn new(core: &mut CoreState, now: Instant) -> Self {
    core.set_burst_cap(BURST_BYTE_MAX);
    Self {
      filter: DelayFilter::new(now),
      queue_delay: Duration::ZERO,
      slowdown_until: None,
      slowdown_stamp: now,
      probe_until: None,
      prior_cwnd: 0,
      loss_until: None,
    }
  }

  pub(crate) fn from_core(core: &mut CoreState, now: Instant) -> Self {
    core.state = CongestionState::CongestionAvoidance;
    Self::new(core, now)
  }

  #[inline]
  pub(crate) const fn queue_delay(&self) -> Duration {
    self.queue_delay
  }

  pub(crate) fn on_ack_with(
    &mut self,
    core: &mut CoreState,
    sample: &AckSample,
    owd: Option<Duration>,
    _app_limited: bool,
  ) {
    let now = sample.now;
    core.note_ack(sample);
    let probing = self.check_probe(core, now);
    let value = owd.unwrap_or_else(|| sample.rtt.saturating_sub(sample.ack_delay));
    let (current, base) = self.filter.note(now, value);
    self.filter.sample_stamp = now;
    let queuing = current.saturating_sub(base);
    self.queue_delay = queuing;
    core.min_rtt = Some(base);
    self.exit_slowdown(core, now);
    if probing {
      Self::finish(core);
      return;
    }
    let target = Self::target_delay(core);
    if core.state == CongestionState::SlowStart {
      if queuing >= mul_dur(target, SLOW_START_EXIT_NUM, SLOW_START_EXIT_DEN) {
        core.state = CongestionState::CongestionAvoidance;
        core.ssthresh = core.cwnd;
      } else {
        if sample.acked_byte > 0 {
          let half = u64::from(sample.acked_byte) / 2;
          core.cwnd = core.cwnd.saturating_add(half.max(1));
        }
        Self::finish(core);
        return;
      }
    }
    if self.slowdown_until.is_some() {
      Self::finish(core);
      return;
    }
    if queuing >= target {
      let excess = micro(queuing - target);
      let span = micro(target).max(1);
      let cwnd = core.cwnd.max(1);
      let dec = mul_div(cwnd, excess, span).min(cwnd / 2).max(1);
      core.cwnd = core.cwnd.saturating_sub(dec);
    } else {
      let acked = u64::from(sample.acked_byte);
      if acked > 0 {
        let head = micro(target - queuing);
        let span = micro(target).max(1);
        let cwnd = core.cwnd.max(1);
        let unit = mul_div(MSS_BYTE, acked, cwnd);
        let gain = Self::adaptive_gain(target, base);
        let inc = mul_div(mul_div(unit, head, span), 1, gain);
        core.cwnd = core.cwnd.saturating_add(inc.min(acked));
      }
    }
    self.maybe_slowdown(core, now);
    Self::finish(core);
  }

  pub(crate) fn on_loss(&mut self, core: &mut CoreState, sample: &LossSample) {
    core.note_loss(sample);
    let ready = self.loss_until.is_none_or(|until| sample.now >= until);
    if !sample.persistent && !ready {
      return;
    }
    self.slowdown_until = None;
    self.probe_until = None;
    self.prior_cwnd = 0;
    let floor = core.cfg.min_cwnd.max(1);
    if sample.persistent {
      core.cwnd = floor;
    } else {
      core.cwnd = (core.cwnd.saturating_mul(LOSS_DECAY_NUM) / LOSS_DECAY_DEN).max(floor);
    }
    core.ssthresh = core.cwnd;
    core.state = CongestionState::CongestionAvoidance;
    let span = core.srtt.max(MIN_COOLDOWN);
    self.loss_until = Some(deadline(sample.now, span));
    Self::finish(core);
  }

  pub(crate) fn on_timeout(&mut self, core: &mut CoreState, now: Instant) {
    let floor = core.cfg.min_cwnd.max(1);
    core.inflight = 0;
    core.cwnd = floor;
    core.ssthresh = floor;
    core.state = CongestionState::CongestionAvoidance;
    self.slowdown_until = None;
    self.probe_until = None;
    self.prior_cwnd = 0;
    self.slowdown_stamp = now;
    let span = core.srtt.max(MIN_COOLDOWN);
    self.loss_until = Some(deadline(now, span));
    Self::finish(core);
  }

  pub(crate) fn on_ecn_ce(&mut self, core: &mut CoreState, now: Instant) {
    if self.loss_until.is_some_and(|until| now < until) {
      return;
    }
    let floor = core.cfg.min_cwnd.max(1);
    let trimmed = mul_div(core.cwnd, ECN_BETA_PPM, 1_000_000).max(floor);
    core.cwnd = trimmed;
    core.ssthresh = trimmed;
    core.state = CongestionState::CongestionAvoidance;
    let span = core.srtt.max(MIN_COOLDOWN);
    self.loss_until = Some(deadline(now, span));
    Self::finish(core);
  }

  #[inline]
  fn finish(core: &mut CoreState) {
    core.clamp_cwnd();
    core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
  }

  #[inline]
  fn target_delay(core: &CoreState) -> Duration {
    core.cfg.target_queue_delay.max(Duration::from_micros(1))
  }

  fn adaptive_gain(target: Duration, base: Duration) -> u64 {
    let span = micro(target);
    let step = micro(base).max(1);
    let scaled = span
      .saturating_mul(2)
      .saturating_add(step.saturating_sub(1));
    GAIN_CAP.min(mul_div(scaled, 1, step))
  }

  fn check_probe(&mut self, core: &mut CoreState, now: Instant) -> bool {
    if let Some(until) = self.probe_until {
      if now >= until {
        let floor = core.cfg.min_cwnd.max(1);
        core.cwnd = self.prior_cwnd.max(floor);
        core.clamp_cwnd();
        self.probe_until = None;
        self.prior_cwnd = 0;
        core.state = CongestionState::CongestionAvoidance;
        core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
        self.slowdown_stamp = now;
        return false;
      }
      return true;
    }
    if self.slowdown_until.is_none()
      && now.saturating_duration_since(self.filter.sample_stamp) >= BASE_SLOT
    {
      let floor = core.cfg.min_cwnd.max(1);
      if core.cwnd > floor {
        self.prior_cwnd = core.cwnd;
        core.cwnd = floor;
        core.state = CongestionState::ProbeRtt;
        self.probe_until = Some(deadline(now, PROBE_SPAN));
        core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
        return true;
      }
    }
    false
  }

  fn maybe_slowdown(&mut self, core: &mut CoreState, now: Instant) {
    if self.slowdown_until.is_some() {
      return;
    }
    let rhythm = INITIAL_SLOWDOWN.saturating_mul(2).max(SLOWDOWN_MIN);
    if now.saturating_duration_since(self.slowdown_stamp) < rhythm {
      return;
    }
    self.slowdown_stamp = now;
    let floor = core.cfg.min_cwnd.max(1);
    let drain_floor = floor.saturating_mul(2);
    if core.cwnd > drain_floor {
      self.prior_cwnd = core.cwnd;
      core.cwnd = drain_floor;
      core.ssthresh = core.cwnd;
      self.slowdown_until = Some(deadline(now, SLOWDOWN_SPAN));
    }
  }

  fn exit_slowdown(&mut self, core: &mut CoreState, now: Instant) {
    if let Some(until) = self.slowdown_until
      && now >= until
    {
      let floor = core.cfg.min_cwnd.max(1);
      core.cwnd = self.prior_cwnd.max(floor);
      core.clamp_cwnd();
      self.slowdown_until = None;
      self.prior_cwnd = 0;
    }
  }
}
