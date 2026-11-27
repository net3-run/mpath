use std::time::{Duration, Instant};

use crate::num::mul_div_ppm;

/// One timestamped observation tracked inside [`MinMax`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MinMaxSample {
  pub time: u64,
  pub value: u64,
}

/// Kathleen Nichols 3-sample O(1) sliding-window extrema filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MinMax {
  window: u64,
  sample_arr: [MinMaxSample; 3],
  initialized: bool,
}

impl MinMax {
  /// Empty filter with sliding `window` span in caller time units (rounds or microseconds).
  #[must_use]
  pub const fn new(window: u64) -> Self {
    Self {
      window,
      sample_arr: [MinMaxSample { time: 0, value: 0 }; 3],
      initialized: false,
    }
  }

  /// Pre-seeded filter initialized to `value` at `time`.
  #[must_use]
  pub const fn filled(value: u64, time: u64, window: u64) -> Self {
    let s = MinMaxSample { time, value };
    Self {
      window,
      sample_arr: [s; 3],
      initialized: value > 0,
    }
  }

  #[inline]
  pub const fn set_window(&mut self, window: u64) {
    self.window = window;
  }

  #[inline]
  pub const fn reset(&mut self, time: u64, value: u64) {
    let s = MinMaxSample { time, value };
    self.sample_arr = [s; 3];
    self.initialized = true;
  }

  #[inline]
  fn subwin_update(&mut self, sample: MinMaxSample) {
    let dt = sample.time.saturating_sub(self.sample_arr[0].time);
    if dt > self.window {
      self.sample_arr[0] = self.sample_arr[1];
      self.sample_arr[1] = self.sample_arr[2];
      self.sample_arr[2] = sample;
      if sample.time.saturating_sub(self.sample_arr[0].time) > self.window {
        self.sample_arr[0] = self.sample_arr[1];
        self.sample_arr[1] = self.sample_arr[2];
        self.sample_arr[2] = sample;
      }
    } else if self.sample_arr[1].time == self.sample_arr[0].time && dt > self.window / 4 {
      self.sample_arr[2] = sample;
      self.sample_arr[1] = sample;
    } else if self.sample_arr[2].time == self.sample_arr[1].time && dt > self.window / 2 {
      self.sample_arr[2] = sample;
    }
  }

  /// Inserts `(time, value)` into the max tracker in O(1); returns current maximum.
  #[inline]
  pub fn update_max(&mut self, time: u64, value: u64) -> u64 {
    if self.initialized && time < self.sample_arr[2].time {
      return self.sample_arr[0].value;
    }
    let sample = MinMaxSample { time, value };
    if !self.initialized
      || value >= self.sample_arr[0].value
      || time.saturating_sub(self.sample_arr[2].time) > self.window
    {
      self.reset(time, value);
      return value;
    }
    if value >= self.sample_arr[1].value {
      self.sample_arr[2] = sample;
      self.sample_arr[1] = sample;
    } else if value >= self.sample_arr[2].value {
      self.sample_arr[2] = sample;
    }
    self.subwin_update(sample);
    self.sample_arr[0].value
  }

  /// Inserts `(time, value)` into the min tracker in O(1); returns current minimum.
  #[inline]
  pub fn update_min(&mut self, time: u64, value: u64) -> u64 {
    if self.initialized && time < self.sample_arr[2].time {
      return self.sample_arr[0].value;
    }
    let sample = MinMaxSample { time, value };
    if !self.initialized
      || value <= self.sample_arr[0].value
      || time.saturating_sub(self.sample_arr[2].time) > self.window
    {
      self.reset(time, value);
      return value;
    }
    if value <= self.sample_arr[1].value {
      self.sample_arr[2] = sample;
      self.sample_arr[1] = sample;
    } else if value <= self.sample_arr[2].value {
      self.sample_arr[2] = sample;
    }
    self.subwin_update(sample);
    self.sample_arr[0].value
  }

  /// Scales all tracked samples by `ppm / 1_000_000`, flooring non-zero entries at `min_val`.
  #[inline]
  pub fn scale_all_ppm(&mut self, ppm: u64, min_val: u64) -> u64 {
    if !self.initialized {
      return 0;
    }
    for s in &mut self.sample_arr {
      if s.value > 0 {
        s.value = mul_div_ppm(s.value, ppm).max(min_val);
      }
    }
    self.sample_arr[0].value
  }

  /// Clamps all tracked samples to `cap`.
  #[inline]
  pub const fn clamp_all(&mut self, cap: u64) -> u64 {
    if !self.initialized {
      return 0;
    }
    let mut idx = 0;
    while idx < 3 {
      if self.sample_arr[idx].value > cap {
        self.sample_arr[idx].value = cap;
      }
      idx += 1;
    }
    self.sample_arr[0].value
  }

  /// Re-anchors tracked timestamps after an idle period without losing peak value.
  #[inline]
  pub const fn reset_time(&mut self, time: u64) {
    if self.initialized {
      let mut idx = 0;
      while idx < 3 {
        self.sample_arr[idx].time = time;
        idx += 1;
      }
    }
  }

  /// Current extrema value (`0` if uninitialized).
  #[must_use]
  #[inline]
  pub const fn value(&self) -> u64 {
    if self.initialized {
      self.sample_arr[0].value
    } else {
      0
    }
  }
}

/// O(1) time-windowed maximum filter preserving `WindowedMax<N>` ergonomics over [`MinMax`].
#[derive(Clone, Debug)]
pub struct WindowedMax<const N: usize> {
  inner: MinMax,
  base: Instant,
}

impl<const N: usize> WindowedMax<N> {
  /// Empty filter seeded at `now`.
  #[must_use]
  pub const fn new(now: Instant) -> Self {
    Self::filled(0, now)
  }

  /// Filter pre-seeded with `value` (e.g. mode handoff).
  #[must_use]
  pub const fn filled(value: u64, now: Instant) -> Self {
    Self {
      inner: MinMax::filled(value, 0, N as u64),
      base: now,
    }
  }

  /// Records `estimate` over an `N * slot_span` sliding window in O(1); returns window max.
  pub fn record(&mut self, estimate: u64, slot_span: Duration, now: Instant) -> u64 {
    if N == 0 {
      return 0;
    }
    let span_us = u64::try_from(slot_span.as_micros()).unwrap_or(u64::MAX);
    self
      .inner
      .set_window((N as u64).saturating_mul(span_us.max(1)));
    let time_us =
      u64::try_from(now.saturating_duration_since(self.base).as_micros()).unwrap_or(u64::MAX);
    self.inner.update_max(time_us, estimate)
  }

  /// Multiplies every non-zero sample by `ppm / 1_000_000` (clamped at `min_val`); returns new max.
  pub fn scale_all_ppm(&mut self, ppm: u64, min_val: u64) -> u64 {
    self.inner.scale_all_ppm(ppm, min_val)
  }

  /// Clamps every sample to `cap`; returns the updated maximum.
  pub fn clamp_all(&mut self, cap: u64) -> u64 {
    self.inner.clamp_all(cap)
  }

  /// Re-anchors the filter timestamps after a timeout without discarding peak history.
  #[inline]
  pub fn reset_stamp(&mut self, now: Instant) {
    let time_us =
      u64::try_from(now.saturating_duration_since(self.base).as_micros()).unwrap_or(u64::MAX);
    self.inner.reset_time(time_us);
  }

  /// Current maximum across the window.
  #[must_use]
  #[inline]
  pub const fn value(&self) -> u64 {
    self.inner.value()
  }
}
