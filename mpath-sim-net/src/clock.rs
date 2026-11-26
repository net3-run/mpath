use std::{
  task::Waker,
  time::{Duration, Instant},
};

/// Virtual monotonic microsecond clock decoupling simulations from wall-clock sleeps.
#[derive(Debug)]
pub struct SimClock {
  base: Instant,
  now_us: u64,
  wake_li: Vec<(u64, Waker)>,
}

impl SimClock {
  #[must_use]
  pub fn new(base: Instant) -> Self {
    Self {
      base,
      now_us: 0,
      wake_li: Vec::new(),
    }
  }

  #[must_use]
  pub fn now(&self) -> Instant {
    self.base + Duration::from_micros(self.now_us)
  }

  #[must_use]
  pub const fn now_us(&self) -> u64 {
    self.now_us
  }

  #[must_use]
  pub const fn elapsed(&self) -> Duration {
    Duration::from_micros(self.now_us)
  }

  pub fn schedule_wake(&mut self, at_us: u64, waker: &Waker) {
    if at_us <= self.now_us {
      waker.wake_by_ref();
      return;
    }
    if self
      .wake_li
      .iter()
      .any(|(ts, existing)| *ts == at_us && existing.will_wake(waker))
    {
      return;
    }
    self.wake_li.push((at_us, waker.clone()));
  }

  #[must_use]
  pub fn next_wake_us(&self) -> Option<u64> {
    self.wake_li.iter().map(|(ts, _)| *ts).min()
  }

  pub fn advance_to(&mut self, target_us: u64) {
    if target_us > self.now_us {
      self.now_us = target_us;
    }
    let now = self.now_us;
    let mut i = 0;
    while i < self.wake_li.len() {
      if self.wake_li[i].0 <= now {
        let (_, waker) = self.wake_li.swap_remove(i);
        waker.wake();
      } else {
        i += 1;
      }
    }
  }

  pub fn advance_by(&mut self, dur: Duration) {
    let delta = u64::try_from(dur.as_micros()).unwrap_or(u64::MAX);
    self.advance_to(self.now_us.saturating_add(delta));
  }
}
