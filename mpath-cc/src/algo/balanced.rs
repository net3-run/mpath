use std::time::{Duration, Instant};

use super::{ECN_BETA_PPM, UNSET_US};
use crate::{
  AckSample, CongestionState, CoreState, LossSample, MSS_BYTE, micro, mul_div, mul_div_ppm,
};

/// Byte-scaled RFC 9438 CUBIC `C = 0.4 * MSS_BYTE = 2 * MSS_BYTE / 5`.
const CUBIC_C_NUM: u128 = 2 * (MSS_BYTE as u128);
const CUBIC_C_DEN_MS3: u128 = 5 * 1_000_000_000;
const LOSS_BETA_NUM: u64 = 1;
const LOSS_BETA_DEN: u64 = 2;
const MIN_COOLDOWN_US: u64 = 10_000;
const MIN_CURVE_MS: u64 = 1;

/// Exact floor integer cube root `floor(cbrt(n))` without floating-point ops.
#[inline]
const fn icbrt_u128(n: u128) -> u64 {
  if n == 0 {
    return 0;
  }
  let mut x = 1u128 << ((128 - n.leading_zeros()).div_ceil(3));
  loop {
    let x2 = x.saturating_mul(x);
    let next = (2 * x + n / x2) / 3;
    if next >= x {
      return x as u64;
    }
    x = next;
  }
}

/// CUBIC-style controller state using integer fixed-point math and cached `K`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct BalancedState {
  epoch_start_us: u64,
  epoch_cwnd: u64,
  w_max: u64,
  k_ms: u64,
  loss_until_us: u64,
}

impl BalancedState {
  #[must_use]
  pub(crate) const fn new() -> Self {
    Self {
      epoch_start_us: UNSET_US,
      epoch_cwnd: 0,
      w_max: 0,
      k_ms: 0,
      loss_until_us: UNSET_US,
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
      epoch_start_us: UNSET_US,
      epoch_cwnd: core.cwnd,
      w_max,
      k_ms: 0,
      loss_until_us: core.rel_us(now),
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
    let now_us = core.rel_us(sample.now);
    if core.state == CongestionState::Recovery {
      let done = self.loss_until_us == UNSET_US || now_us >= self.loss_until_us;
      if !done {
        core.clamp_cwnd();
        core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
        return;
      }
      core.state = CongestionState::CongestionAvoidance;
      self.start_epoch(core, now_us);
    }
    if core.state == CongestionState::SlowStart {
      core.cwnd = core.cwnd.saturating_add(u64::from(sample.acked_byte));
      if core.cwnd >= core.ssthresh {
        core.state = CongestionState::CongestionAvoidance;
        self.start_epoch(core, now_us);
      }
    } else {
      if core.state != CongestionState::CongestionAvoidance {
        core.state = CongestionState::CongestionAvoidance;
        self.start_epoch(core, now_us);
      }
      self.grow_cubic(core, sample, now_us);
    }
    core.clamp_cwnd();
    core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
  }

  pub(crate) fn on_loss(&mut self, core: &mut CoreState, sample: &LossSample) {
    core.note_loss(sample);
    let now_us = core.rel_us(sample.now);
    let ready = self.loss_until_us == UNSET_US || now_us >= self.loss_until_us;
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
    self.epoch_start_us = UNSET_US;
    self.epoch_cwnd = core.cwnd;
    self.k_ms = 0;
    let span_us = micro(core.srtt).max(MIN_COOLDOWN_US);
    self.loss_until_us = now_us.saturating_add(span_us);
    core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
  }

  pub(crate) fn on_timeout(&mut self, core: &mut CoreState, now: Instant) {
    let floor = core.cfg.min_cwnd.max(1);
    let prior = core.cwnd;
    let now_us = core.rel_us(now);
    core.inflight = 0;
    core.ssthresh = (prior.saturating_mul(LOSS_BETA_NUM) / LOSS_BETA_DEN).max(floor);
    core.cwnd = floor;
    core.state = CongestionState::SlowStart;
    self.epoch_start_us = UNSET_US;
    self.epoch_cwnd = floor;
    self.w_max = prior;
    self.k_ms = 0;
    let span_us = micro(core.srtt).max(MIN_COOLDOWN_US);
    self.loss_until_us = now_us.saturating_add(span_us);
    core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
  }

  pub(crate) fn on_ecn_ce(&mut self, core: &mut CoreState, now: Instant) {
    let now_us = core.rel_us(now);
    if self.loss_until_us != UNSET_US && now_us < self.loss_until_us {
      return;
    }
    let floor = core.cfg.min_cwnd.max(1);
    let trimmed = mul_div_ppm(core.cwnd, ECN_BETA_PPM).max(floor);
    self.w_max = core.cwnd;
    core.ssthresh = trimmed;
    core.cwnd = trimmed;
    core.state = CongestionState::Recovery;
    self.epoch_start_us = UNSET_US;
    self.epoch_cwnd = trimmed;
    self.k_ms = 0;
    let span_us = micro(core.srtt).max(MIN_COOLDOWN_US);
    self.loss_until_us = now_us.saturating_add(span_us);
    core.pace_from_cwnd(core.cfg.pacing_gain_ppm);
  }

  #[inline]
  fn start_epoch(&mut self, core: &CoreState, now_us: u64) {
    let min = core.cfg.min_cwnd.max(1);
    self.epoch_start_us = now_us;
    self.epoch_cwnd = core.cwnd;
    if self.w_max < core.cwnd {
      self.w_max = core.cwnd;
    }
    let w_max = self.w_max.max(min);
    let start = self.epoch_cwnd.max(min);
    self.k_ms = if w_max > start {
      icbrt_u128(u128::from(w_max - start) * CUBIC_C_DEN_MS3 / CUBIC_C_NUM)
    } else {
      0
    };
  }

  fn grow_cubic(&mut self, core: &mut CoreState, sample: &AckSample, now_us: u64) {
    if self.epoch_start_us == UNSET_US {
      self.start_epoch(core, now_us);
    }
    let target = self.cubic_target(core, now_us);
    let cwnd = core.cwnd.max(1);
    let acked = u64::from(sample.acked_byte);
    let inc = if target > cwnd {
      mul_div(target - cwnd, acked, cwnd)
    } else {
      mul_div(MSS_BYTE, acked, cwnd)
    };
    core.cwnd = core.cwnd.saturating_add(inc.min(acked));
  }

  fn cubic_target(&self, core: &CoreState, now_us: u64) -> u64 {
    let min = core.cfg.min_cwnd.max(1);
    let max = core.cfg.max_cwnd.max(min);
    let w_max = self.w_max.max(min);
    let srtt_ms = (micro(core.srtt) / 1_000).max(MIN_CURVE_MS);
    let elapsed_ms = if self.epoch_start_us == UNSET_US {
      0
    } else {
      now_us.saturating_sub(self.epoch_start_us) / 1_000
    };
    let t_ms = elapsed_ms.saturating_add(srtt_ms);
    let diff = u128::from(t_ms.abs_diff(self.k_ms));
    let delta = diff
      .saturating_mul(diff)
      .saturating_mul(diff)
      .saturating_mul(CUBIC_C_NUM)
      / CUBIC_C_DEN_MS3;
    let delta_u64 = u64::try_from(delta).unwrap_or(u64::MAX);
    let value = if t_ms < self.k_ms {
      w_max.saturating_sub(delta_u64)
    } else {
      w_max.saturating_add(delta_u64)
    };
    value.clamp(min, max)
  }
}
