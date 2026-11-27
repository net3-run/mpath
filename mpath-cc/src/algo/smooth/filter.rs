use std::time::{Duration, Instant};

use crate::mul_dur;

pub(super) const BASE_SLOT: Duration = Duration::from_secs(60);
const BASE_SLOT_CNT: usize = 10;
const BASE_SLOT_TTL: Duration = Duration::from_secs(BASE_SLOT_CNT as u64 * 60);
const CURRENT_FILTER_CNT: usize = 4;
const CUR_SAMPLE_TTL: Duration = Duration::from_secs(60);

/// RFC 6817 10-minute rolling baseline and 4-sample current delay filter.
#[derive(Clone, Debug)]
pub(super) struct DelayFilter {
  base_ring: [Duration; BASE_SLOT_CNT],
  base_stamp: [Instant; BASE_SLOT_CNT],
  base_pos: usize,
  base_epoch: Instant,
  cur_ring: [Duration; CURRENT_FILTER_CNT],
  cur_stamp: [Instant; CURRENT_FILTER_CNT],
  cur_pos: usize,
  pub(super) sample_stamp: Instant,
}

impl DelayFilter {
  pub(super) fn new(now: Instant) -> Self {
    Self {
      base_ring: [Duration::MAX; BASE_SLOT_CNT],
      base_stamp: [now; BASE_SLOT_CNT],
      base_pos: 0,
      base_epoch: now,
      cur_ring: [Duration::MAX; CURRENT_FILTER_CNT],
      cur_stamp: [now; CURRENT_FILTER_CNT],
      cur_pos: 0,
      sample_stamp: now,
    }
  }

  pub(super) fn note(&mut self, now: Instant, value: Duration) -> (Duration, Duration) {
    self.cur_ring[self.cur_pos] = value;
    self.cur_stamp[self.cur_pos] = now;
    self.cur_pos = (self.cur_pos + 1) % CURRENT_FILTER_CNT;
    let current = self.cur_min(now);

    let elapsed = now.saturating_duration_since(self.base_epoch);
    let slot = elapsed.as_secs() / BASE_SLOT.as_secs();
    if slot > 0 {
      let step_cnt = slot.min(BASE_SLOT_CNT as u64);
      for offset in 1..=step_cnt {
        let idx = (self.base_pos + offset as usize) % BASE_SLOT_CNT;
        self.base_ring[idx] = Duration::MAX;
        self.base_stamp[idx] = now;
      }
      self.base_pos = (self.base_pos + step_cnt as usize) % BASE_SLOT_CNT;
      self.base_epoch += mul_dur(BASE_SLOT, step_cnt, 1);
    }
    self.base_ring[self.base_pos] = self.base_ring[self.base_pos].min(value);
    self.base_stamp[self.base_pos] = now;
    let base = self.base_min(now);
    (current, base)
  }

  fn cur_min(&self, now: Instant) -> Duration {
    self
      .cur_ring
      .iter()
      .zip(self.cur_stamp.iter())
      .filter(|(_, stamp)| now.saturating_duration_since(**stamp) < CUR_SAMPLE_TTL)
      .map(|(value, _)| *value)
      .min()
      .unwrap_or(Duration::MAX)
  }

  fn base_min(&self, now: Instant) -> Duration {
    self
      .base_ring
      .iter()
      .zip(self.base_stamp.iter())
      .filter(|(_, stamp)| now.saturating_duration_since(**stamp) < BASE_SLOT_TTL)
      .map(|(value, _)| *value)
      .min()
      .unwrap_or(Duration::MAX)
  }
}
