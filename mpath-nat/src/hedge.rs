//! Shared EWMA latency health and adaptive hedged-race delay used by every
//! racing resolver/prober in the workspace.

use std::time::Duration;

const CLAMP_MIN_US: u32 = 1_000;
const CLAMP_MAX_US: u32 = 5_000_000;
const FAIL_STREAK_MAX: u8 = 8;
const COOLDOWN_BASE_NS: u64 = 2_000_000_000;
const COOLDOWN_MAX_NS: u64 = 60_000_000_000;
const COOLDOWN_SHIFT_MAX: u8 = 5;

/// EWMA round-trip estimate plus cooldown state for one raced source.
#[derive(Clone, Copy, Debug, Default)]
pub struct EwmaRtt {
  pub ewma_rtt_us: u32,
  pub fail_streak: u8,
  pub cooldown_until_ns: u64,
  pub ok_cnt: u32,
}

impl EwmaRtt {
  #[must_use]
  pub const fn new(init_rtt_us: u32) -> Self {
    Self {
      ewma_rtt_us: init_rtt_us,
      fail_streak: 0,
      cooldown_until_ns: 0,
      ok_cnt: 0,
    }
  }

  /// Folds one successful RTT sample into the EWMA with alpha `1/4`.
  pub fn record_ok(&mut self, rtt_us: u32) {
    let clamped = rtt_us.clamp(CLAMP_MIN_US, CLAMP_MAX_US);
    if self.ok_cnt == 0 {
      self.ewma_rtt_us = clamped;
    } else {
      self.ewma_rtt_us = ((u64::from(self.ewma_rtt_us) * 3 + u64::from(clamped)) / 4) as u32;
    }
    self.fail_streak = 0;
    self.cooldown_until_ns = 0;
    self.ok_cnt = self.ok_cnt.saturating_add(1);
  }

  /// Records a failure and backs off exponentially up to the cooldown cap.
  pub fn record_fail(&mut self, now_ns: u64) {
    self.fail_streak = self.fail_streak.saturating_add(1).min(FAIL_STREAK_MAX);
    let shift = u32::from(self.fail_streak.saturating_sub(1).min(COOLDOWN_SHIFT_MAX));
    self.cooldown_until_ns =
      now_ns.saturating_add((COOLDOWN_BASE_NS << shift).min(COOLDOWN_MAX_NS));
  }

  #[must_use]
  pub const fn in_cooldown(&self, now_ns: u64) -> bool {
    self.cooldown_until_ns > now_ns
  }
}

/// Derives the hedged-race delay from the p75 of observed RTTs scaled by `3/2`,
/// clamped into `[min_ms, max_ms]`. Falls back to `fallback` before any sample.
#[must_use]
pub fn adaptive_hedge_delay(
  rtt_li: &mut [u32],
  fallback: Duration,
  min_ms: u64,
  max_ms: u64,
) -> Duration {
  if rtt_li.is_empty() {
    return fallback;
  }
  let idx = (rtt_li.len().saturating_mul(3) / 4).min(rtt_li.len() - 1);
  let (_, &mut p75, _) = rtt_li.select_nth_unstable(idx);
  let (lo, hi) = if min_ms <= max_ms {
    (min_ms, max_ms)
  } else {
    (max_ms, min_ms)
  };
  let ms = ((u64::from(p75) * 3 / 2) / 1000).clamp(lo, hi);
  Duration::from_millis(ms)
}
