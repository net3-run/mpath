use std::time::{Duration, Instant};

use crate::num::mul_div;

/// Time-slotted sliding-window maximum filter shared by rate estimators.
#[derive(Clone, Debug)]
pub struct WindowedMax<const N: usize> {
  ring: [u64; N],
  pos: usize,
  stamp: Instant,
}

impl<const N: usize> WindowedMax<N> {
  /// Empty filter seeded at `now`.
  #[must_use]
  pub const fn new(now: Instant) -> Self {
    Self::filled(0, now)
  }

  /// Filter pre-seeded with `value` across all `N` slots (e.g. mode handoff).
  #[must_use]
  pub const fn filled(value: u64, now: Instant) -> Self {
    Self {
      ring: [value; N],
      pos: 0,
      stamp: now,
    }
  }

  /// Records a sample, rolling to the next slot once `slot_span` elapsed; returns window max.
  pub fn record(&mut self, estimate: u64, slot_span: Duration, now: Instant) -> u64 {
    if N == 0 {
      return 0;
    }
    let elapsed = now.saturating_duration_since(self.stamp);
    if !slot_span.is_zero() && elapsed >= slot_span {
      let steps = (elapsed.as_nanos() / slot_span.as_nanos().max(1)).min(N as u128) as usize;
      for offset in 1..steps {
        self.ring[(self.pos + offset) % N] = 0;
      }
      self.pos = (self.pos + steps) % N;
      self.ring[self.pos] = estimate;
      self.stamp = now;
    } else {
      let slot = &mut self.ring[self.pos];
      *slot = (*slot).max(estimate);
    }
    self.value()
  }

  /// Multiplies every non-zero slot by `ppm / 1_000_000` (clamped at `min_val`); returns new max.
  pub fn scale_all_ppm(&mut self, ppm: u64, min_val: u64) -> u64 {
    for slot in &mut self.ring {
      if *slot > 0 {
        *slot = mul_div(*slot, ppm, 1_000_000).max(min_val);
      }
    }
    self.value()
  }

  /// Clamps every slot to `cap`; returns the updated maximum.
  pub fn clamp_all(&mut self, cap: u64) -> u64 {
    for slot in &mut self.ring {
      if *slot > cap {
        *slot = cap;
      }
    }
    self.value()
  }

  /// Re-anchors the slot timer after a timeout without discarding peak history.
  #[inline]
  pub fn reset_stamp(&mut self, now: Instant) {
    self.stamp = now;
  }

  /// Current maximum across the window.
  #[must_use]
  #[inline]
  pub fn value(&self) -> u64 {
    self.ring.iter().copied().max().unwrap_or(0)
  }
}
