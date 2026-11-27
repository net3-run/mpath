use std::time::{Duration, Instant};

use super::{ECN_BETA_PPM, UNSET_US};
use crate::{
  AckSample, CongestionState, CoreState, LossSample, MSS_BYTE, micro, mul_div, mul_div_ppm,
};

mod filter;

use filter::{BASE_SLOT_US, DelayFilter};

const PROBE_SPAN_US: u64 = 200_000;
const INITIAL_BURST_BYTE_MAX: u32 = 8 * 1024;
const BURST_BYTE_MAX: u32 = 32 * 1024;
const GAIN_CAP: u64 = 16;
const LOSS_DECAY_NUM: u64 = 3;
const LOSS_DECAY_DEN: u64 = 5;
const MIN_COOLDOWN_US: u64 = 10_000;
const SLOW_START_EXIT_NUM: u64 = 3;
const SLOW_START_EXIT_DEN: u64 = 4;
const SLOWDOWN_SPAN_US: u64 = 200_000;
const INITIAL_SLOWDOWN_US: u64 = 30_000_000;
const SLOWDOWN_MIN_US: u64 = 60_000_000;

/// RFC 6817 LEDBAT++ delay-gradient yielding controller state.
#[derive(Clone, Debug)]
pub(crate) struct SmoothState {
  filter: DelayFilter,
  queue_delay_us: u32,
  slowdown_until_us: u64,
  slowdown_stamp_us: u64,
  probe_until_us: u64,
  prior_cwnd: u64,
  loss_until_us: u64,
}

impl SmoothState {
  #[must_use]
  pub(crate) fn new(core: &mut CoreState, now: Instant) -> Self {
    let now_us = core.rel_us(now);
    core.set_burst_cap(INITIAL_BURST_BYTE_MAX);
    Self {
      filter: DelayFilter::new(now_us),
      queue_delay_us: 0,
      slowdown_until_us: UNSET_US,
      slowdown_stamp_us: now_us,
      probe_until_us: UNSET_US,
      prior_cwnd: 0,
      loss_until_us: UNSET_US,
    }
  }

  pub(crate) fn from_core(core: &mut CoreState, now: Instant) -> Self {
    core.state = CongestionState::CongestionAvoidance;
    Self::new(core, now)
  }

  #[inline]
  pub(crate) const fn queue_delay(&self) -> Duration {
    Duration::from_micros(self.queue_delay_us as u64)
  }

  pub(crate) fn on_ack_with(
    &mut self,
    core: &mut CoreState,
    sample: &AckSample,
    owd: Option<Duration>,
    _app_limited: bool,
  ) {
    let now_us = core.rel_us(sample.now);
    core.note_ack(sample);
    let probing = self.check_probe(core, now_us);
    let value = owd.unwrap_or_else(|| sample.rtt.saturating_sub(sample.ack_delay));
    let value_us = u32::try_from(micro(value)).unwrap_or(u32::MAX - 1);
    let (current_us, base_us) = self.filter.note(now_us, value_us);
    self.filter.sample_stamp_us = now_us;
    let queuing_us = current_us.saturating_sub(base_us);
    self.queue_delay_us = queuing_us;
    core.min_rtt = Some(Duration::from_micros(u64::from(base_us)));
    self.exit_slowdown(core, now_us);
    if probing {
      Self::finish(core);
      return;
    }
    let target_us = Self::target_delay_us(core);
    if core.state == CongestionState::SlowStart {
      if u64::from(queuing_us) >= mul_div(target_us, SLOW_START_EXIT_NUM, SLOW_START_EXIT_DEN) {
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
    if self.slowdown_until_us != UNSET_US {
      Self::finish(core);
      return;
    }
    let q_u64 = u64::from(queuing_us);
    if q_u64 >= target_us {
      let excess = q_u64 - target_us;
      let span = target_us.max(1);
      let cwnd = core.cwnd.max(1);
      // LEDBAT++ scales the window by `acked / cwnd`: one RTT normally carries
      // many ACKs, and applying the full `cwnd * excess / target` on each of
      // them collapses the window exponentially.
      let acked = u64::from(sample.acked_byte);
      let dec = mul_div(acked, excess, span).min(cwnd / 2).max(1);
      core.cwnd = core.cwnd.saturating_sub(dec);
    } else {
      let acked = u64::from(sample.acked_byte);
      if acked > 0 {
        let head = target_us - q_u64;
        let span = target_us.max(1);
        let cwnd = core.cwnd.max(1);
        let unit = mul_div(MSS_BYTE, acked, cwnd);
        let gain = Self::adaptive_gain(target_us, u64::from(base_us));
        let inc = mul_div(mul_div(unit, head, span), 1, gain);
        core.cwnd = core.cwnd.saturating_add(inc.min(acked));
      }
    }
    self.maybe_slowdown(core, now_us);
    Self::finish(core);
  }

  pub(crate) fn on_loss(&mut self, core: &mut CoreState, sample: &LossSample) {
    core.note_loss(sample);
    let now_us = core.rel_us(sample.now);
    let ready = self.loss_until_us == UNSET_US || now_us >= self.loss_until_us;
    if !sample.persistent && !ready {
      return;
    }
    self.slowdown_until_us = UNSET_US;
    self.probe_until_us = UNSET_US;
    self.prior_cwnd = 0;
    let floor = core.cfg.min_cwnd.max(1);
    if sample.persistent {
      core.cwnd = floor;
    } else {
      core.cwnd = (core.cwnd.saturating_mul(LOSS_DECAY_NUM) / LOSS_DECAY_DEN).max(floor);
    }
    core.ssthresh = core.cwnd;
    core.state = CongestionState::CongestionAvoidance;
    let span_us = micro(core.srtt).max(MIN_COOLDOWN_US);
    self.loss_until_us = now_us.saturating_add(span_us);
    Self::finish(core);
  }

  pub(crate) fn on_timeout(&mut self, core: &mut CoreState, now: Instant) {
    let now_us = core.rel_us(now);
    let floor = core.cfg.min_cwnd.max(1);
    core.inflight = 0;
    core.cwnd = floor;
    core.ssthresh = floor;
    core.state = CongestionState::CongestionAvoidance;
    self.slowdown_until_us = UNSET_US;
    self.probe_until_us = UNSET_US;
    self.prior_cwnd = 0;
    self.slowdown_stamp_us = now_us;
    let span_us = micro(core.srtt).max(MIN_COOLDOWN_US);
    self.loss_until_us = now_us.saturating_add(span_us);
    Self::finish(core);
  }

  pub(crate) fn on_ecn_ce(&mut self, core: &mut CoreState, now: Instant) {
    let now_us = core.rel_us(now);
    if self.loss_until_us != UNSET_US && now_us < self.loss_until_us {
      return;
    }
    let floor = core.cfg.min_cwnd.max(1);
    let trimmed = mul_div_ppm(core.cwnd, ECN_BETA_PPM).max(floor);
    core.cwnd = trimmed;
    core.ssthresh = trimmed;
    core.state = CongestionState::CongestionAvoidance;
    let span_us = micro(core.srtt).max(MIN_COOLDOWN_US);
    self.loss_until_us = now_us.saturating_add(span_us);
    Self::finish(core);
  }

  #[inline]
  fn finish(core: &mut CoreState) {
    core.set_burst_cap(BURST_BYTE_MAX);
    core.clamp_cwnd();
    core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
  }

  #[inline]
  fn target_delay_us(core: &CoreState) -> u64 {
    micro(core.cfg.target_queue_delay).max(1)
  }

  fn adaptive_gain(target_us: u64, base_us: u64) -> u64 {
    let step = base_us.max(1);
    let scaled = target_us.saturating_mul(2).saturating_add(step - 1);
    GAIN_CAP.min(mul_div(scaled, 1, step))
  }

  fn check_probe(&mut self, core: &mut CoreState, now_us: u64) -> bool {
    if self.probe_until_us != UNSET_US {
      if now_us >= self.probe_until_us {
        let floor = core.cfg.min_cwnd.max(1);
        core.cwnd = self.prior_cwnd.max(floor);
        core.clamp_cwnd();
        self.probe_until_us = UNSET_US;
        self.prior_cwnd = 0;
        core.state = CongestionState::CongestionAvoidance;
        core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
        self.slowdown_stamp_us = now_us;
        return false;
      }
      return true;
    }
    if self.slowdown_until_us == UNSET_US
      && now_us.saturating_sub(self.filter.sample_stamp_us) >= BASE_SLOT_US
    {
      let floor = core.cfg.min_cwnd.max(1);
      if core.cwnd > floor {
        self.prior_cwnd = core.cwnd;
        core.cwnd = floor;
        core.state = CongestionState::ProbeRtt;
        self.probe_until_us = now_us.saturating_add(PROBE_SPAN_US);
        core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
        return true;
      }
    }
    false
  }

  fn maybe_slowdown(&mut self, core: &mut CoreState, now_us: u64) {
    if self.slowdown_until_us != UNSET_US {
      return;
    }
    let rhythm = INITIAL_SLOWDOWN_US.saturating_mul(2).max(SLOWDOWN_MIN_US);
    if now_us.saturating_sub(self.slowdown_stamp_us) < rhythm {
      return;
    }
    self.slowdown_stamp_us = now_us;
    let floor = core.cfg.min_cwnd.max(1);
    let drain_floor = floor.saturating_mul(2);
    if core.cwnd > drain_floor {
      self.prior_cwnd = core.cwnd;
      core.cwnd = drain_floor;
      core.ssthresh = core.cwnd;
      self.slowdown_until_us = now_us.saturating_add(SLOWDOWN_SPAN_US);
    }
  }

  fn exit_slowdown(&mut self, core: &mut CoreState, now_us: u64) {
    if self.slowdown_until_us != UNSET_US && now_us >= self.slowdown_until_us {
      let floor = core.cfg.min_cwnd.max(1);
      core.cwnd = self.prior_cwnd.max(floor);
      core.clamp_cwnd();
      self.slowdown_until_us = UNSET_US;
      self.prior_cwnd = 0;
    }
  }
}
