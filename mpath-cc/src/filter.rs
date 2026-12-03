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
