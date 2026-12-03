use std::{
  cmp::Reverse,
  collections::BinaryHeap,
  task::Waker,
  time::{Duration, Instant},
};

use ihash::{HashMap, HashMapExt};

use crate::dur_to_us;

/// Virtual monotonic microsecond clock decoupling simulations from wall-clock sleeps.
///
/// Deadlines live in a min-heap and wakers sharing one deadline are coalesced,
/// so re-polling a pending future before the clock advances stays O(1) amortized.
#[derive(Debug)]
pub struct SimClock {
  base: Instant,
  now_us: u64,
  due: BinaryHeap<Reverse<u64>>,
  wake_of: HashMap<u64, Vec<Waker>>,
}

impl SimClock {
  #[must_use]
  pub fn new(base: Instant) -> Self {
    Self {
      base,
      now_us: 0,
      due: BinaryHeap::new(),
      wake_of: HashMap::new(),
    }
  }

  #[must_use]
  pub fn now(&self) -> Instant {
    self
      .base
      .checked_add(Duration::from_micros(self.now_us))
      .unwrap_or(self.base)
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
    let wake_li = self.wake_of.entry(at_us).or_default();
    if wake_li.iter().any(|w| w.will_wake(waker)) {
      return;
    }
    if wake_li.is_empty() {
      self.due.push(Reverse(at_us));
    }
    wake_li.push(waker.clone());
  }

  #[must_use]
  pub fn next_wake_us(&self) -> Option<u64> {
    self.due.peek().map(|Reverse(at_us)| *at_us)
  }

  pub fn advance_to(&mut self, target_us: u64) {
    let mut wake_li = Vec::new();
    self.advance_to_collect(target_us, &mut wake_li);
    for waker in wake_li {
      waker.wake();
    }
  }

  /// Advances virtual time to `target_us` and appends due wakers to `out` so
  /// callers holding a `RefCell` guard can wake them after dropping the borrow.
  pub(crate) fn advance_to_collect(&mut self, target_us: u64, out: &mut Vec<Waker>) {
    if target_us > self.now_us {
      self.now_us = target_us;
    }
    while let Some(&Reverse(at_us)) = self.due.peek() {
      if at_us > self.now_us {
        break;
      }
      self.due.pop();
      if let Some(wake_li) = self.wake_of.remove(&at_us) {
        out.extend(wake_li);
      }
    }
  }

  pub fn advance_by(&mut self, dur: Duration) {
    let delta = dur_to_us(dur);
    self.advance_to(self.now_us.saturating_add(delta));
  }
}
