use super::super::UNSET_US;
use crate::{MSS_BYTE, MinMax, mul_div, mul_div_ppm};

pub(crate) const BW_WIN: usize = 10;
pub(crate) const BW_SLOT_SPAN_MIN_US: u64 = 250_000;
pub(crate) const BW_SAMPLE_MIN_FLOOR_US: u64 = 10_000;
pub(crate) const BW_SAMPLE_MIN_CEIL_US: u64 = 20_000;
pub(crate) const FULL_BW_STEP_MAX: u8 = 3;
pub(crate) const LT_MIN_BYTE: u64 = 32 * MSS_BYTE;
pub(crate) const LT_CLIFF_LOSS_PPM: u32 = 150_000;
pub(crate) const LT_CLEAN_BASE_MAX_PPM: u32 = 40_000;
pub(crate) const LT_CLIFF_DELTA_PPM: u32 = 120_000;
pub(crate) const LT_RAMP_BASE_MAX_PPM: u32 = 200_000;
pub(crate) const LT_RAMP_CLIFF_PPM: u32 = 320_000;
pub(crate) const LT_RAMP_DELTA_PPM: u32 = 160_000;
pub(crate) const LT_BW_SAFETY_NUM: u64 = 95;
pub(crate) const LT_BW_SAFETY_DEN: u64 = 100;
pub(crate) const LT_REFINE_LOSS_PPM: u32 = 60_000;
pub(crate) const LT_VERIFY_FAIL_PPM: u32 = 120_000;
pub(crate) const LT_LOCK_MIN_ROUNDS: u8 = 16;
pub(crate) const LT_SETTLE_FLOOR_MS: u64 = 30;
pub(crate) const LT_SAMPLE_SPAN_FLOOR_US: u64 = 30_000;
pub(crate) const LT_HALF_SPAN_FLOOR_US: u64 = 20_000;
pub(crate) const LT_HALF_SPAN_CEIL_US: u64 = 50_000;
pub(crate) const LT_LIVE_SPAN_FLOOR_US: u64 = 20_000;
pub(crate) const LT_LIVE_MIN_BYTE: u64 = 16 * MSS_BYTE;
pub(crate) const STARTUP_QUEUE_LOSS_PPM: u32 = 50_000;
/// Shallow-queue policer Startup exit threshold when loss spikes or bw stalls.
pub(crate) const STARTUP_POLICER_LOSS_PPM: u32 = 200_000;
/// Upper random-loss threshold above which pacing boost turns off to avoid collapse.
pub(crate) const RANDOM_LOSS_MAX_PPM: u32 = 260_000;
/// Round-to-round loss spike above which loss is treated as policer/congestion cliff.
pub(crate) const RANDOM_LOSS_SPIKE_DELTA_PPM: i32 = 80_000;
/// Consecutive loss events within one round that disable random-loss speed boost.
pub(crate) const RANDOM_LOSS_REPEAT_MAX: u32 = 2;
const FULL_BW_GROWTH_NUM: u64 = 5;
const FULL_BW_GROWTH_DEN: u64 = 4;
pub(crate) const UP_SPAN_MAX: u64 = 4;
pub(crate) const DRAIN_GAIN_PPM: u32 = 500_000;
pub(crate) const CRUISE_GAIN_PPM: u32 = 1_000_000;
pub(crate) const IDLE_INTERVAL_US: u64 = 1_000_000;
pub(crate) const PROBE_UP_STEP_CAP: u8 = 30;
const EXTRA_ACKED_WIN: u64 = 8;
pub(crate) const VIVACE_QUEUE_FLOOR_US: u64 = 25_000;
pub(crate) const VIVACE_GRAD_THRESH_PPM: i32 = 200_000;
pub(crate) const STORM_LOSS_DELTA_PPM: i32 = 150_000;
pub(crate) const LADR_REPEAT_THRESH: u32 = 4;
pub(crate) const LADR_REPEAT_LOSS_MIN_PPM: u32 = 100_000;
pub(crate) const LADR_TRIM_PPM: u64 = 900_000;
/// Queue delay below which a round counts as queue-free: loss there is random
/// (wireless, cross-ocean, ISP policer burst), not congestion.
pub(crate) const RANDOM_LOSS_QUEUE_MAX_US: u64 = 10_000;
/// Ceiling on the random-loss pacing compensation factor, in ppm (`1.25x`).
pub(crate) const RANDOM_LOSS_GAIN_MAX: u64 = 1_250_000;
/// Loss share above which compensation saturates (40%).
pub(crate) const RANDOM_LOSS_CAP_PPM: u32 = 400_000;
/// Per-round growth divisor applied to a loss-trimmed `inflight_lo`.
pub(crate) const INFLIGHT_LO_RECOVER_DIV: u64 = 8;
/// Largest multiplier the periodic policer-unlock probe climbs to.
pub(crate) const LT_PROBE_STEP_MAX: u32 = 8;

#[inline]
pub(crate) fn bw_grew(full_bw: u64, bw: u64) -> bool {
  full_bw == 0 || bw >= mul_div(full_bw, FULL_BW_GROWTH_NUM, FULL_BW_GROWTH_DEN)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HsPhase {
  Startup,
  Drain,
  ProbeBwDown,
  ProbeBwCruise,
  ProbeBwRefill,
  ProbeBwUp,
  ProbeRtt,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ExtraAcked {
  max: MinMax,
  interval_start_us: u64,
  interval_byte: u64,
}

impl ExtraAcked {
  pub(crate) const fn new() -> Self {
    Self {
      max: MinMax::new(EXTRA_ACKED_WIN),
      interval_start_us: UNSET_US,
      interval_byte: 0,
    }
  }

  pub(crate) const fn reset(&mut self) {
    self.max = MinMax::new(EXTRA_ACKED_WIN);
    self.interval_byte = 0;
    self.interval_start_us = UNSET_US;
  }

  #[inline]
  pub(crate) const fn on_app_limited(&mut self) {
    self.interval_byte = 0;
    self.interval_start_us = UNSET_US;
  }

  pub(crate) fn update(
    &mut self,
    now_us: u64,
    acked_byte: u32,
    bw: u64,
    cwnd: u64,
    round_cnt: u64,
  ) {
    let interval_us = if self.interval_start_us == UNSET_US {
      0
    } else {
      now_us.saturating_sub(self.interval_start_us)
    };
    let mut expected = mul_div_ppm(bw, interval_us);
    if self.interval_byte <= expected {
      self.interval_byte = 0;
      self.interval_start_us = now_us;
      expected = 0;
    }
    self.interval_byte = self.interval_byte.saturating_add(u64::from(acked_byte));
    let extra = self.interval_byte.saturating_sub(expected).min(cwnd);
    self.max.update_max(round_cnt, extra);
  }

  #[must_use]
  #[inline]
  pub(crate) const fn value(&self) -> u64 {
    self.max.value()
  }
}
