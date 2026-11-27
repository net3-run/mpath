pub(super) const BASE_SLOT_US: u64 = 60_000_000;
const BASE_SLOT_CNT: usize = 10;
const BASE_SLOT_TTL_US: u64 = 120_000_000;
const CURRENT_FILTER_CNT: usize = 4;
const CUR_SAMPLE_TTL_US: u64 = 60_000_000;

/// RFC 6817 10-minute rolling baseline and 4-sample current delay filter
/// backed by compact integer microseconds (136 B, zero `Instant` bloat).
#[derive(Clone, Copy, Debug)]
pub(super) struct DelayFilter {
  base_ring: [u32; BASE_SLOT_CNT],
  base_stamp_ms: [u32; BASE_SLOT_CNT],
  base_pos: usize,
  base_epoch_us: u64,
  cur_ring: [u32; CURRENT_FILTER_CNT],
  cur_stamp_ms: [u32; CURRENT_FILTER_CNT],
  cur_pos: usize,
  pub(super) sample_stamp_us: u64,
}

impl DelayFilter {
  pub(super) const fn new(now_us: u64) -> Self {
    let now_ms = (now_us / 1_000) as u32;
    Self {
      base_ring: [u32::MAX; BASE_SLOT_CNT],
      base_stamp_ms: [now_ms; BASE_SLOT_CNT],
      base_pos: 0,
      base_epoch_us: now_us,
      cur_ring: [u32::MAX; CURRENT_FILTER_CNT],
      cur_stamp_ms: [now_ms; CURRENT_FILTER_CNT],
      cur_pos: 0,
      sample_stamp_us: now_us,
    }
  }

  pub(super) fn note(&mut self, now_us: u64, value_us: u32) -> (u32, u32) {
    let now_ms = (now_us / 1_000) as u32;
    self.cur_ring[self.cur_pos] = value_us;
    self.cur_stamp_ms[self.cur_pos] = now_ms;
    self.cur_pos = (self.cur_pos + 1) % CURRENT_FILTER_CNT;
    let current = self.cur_min(now_ms);

    let elapsed = now_us.saturating_sub(self.base_epoch_us);
    let slot = elapsed / BASE_SLOT_US;
    if slot > 0 {
      let step_cnt = slot.min(BASE_SLOT_CNT as u64);
      for offset in 1..=step_cnt {
        let idx = (self.base_pos + offset as usize) % BASE_SLOT_CNT;
        self.base_ring[idx] = u32::MAX;
        self.base_stamp_ms[idx] = now_ms;
      }
      self.base_pos = (self.base_pos + step_cnt as usize) % BASE_SLOT_CNT;
      self.base_epoch_us = self
        .base_epoch_us
        .saturating_add(step_cnt.saturating_mul(BASE_SLOT_US));
    }
    self.base_ring[self.base_pos] = self.base_ring[self.base_pos].min(value_us);
    self.base_stamp_ms[self.base_pos] = now_ms;
    let base = self.base_min(now_ms);
    (current, base)
  }

  fn cur_min(&self, now_ms: u32) -> u32 {
    let ttl_ms = (CUR_SAMPLE_TTL_US / 1_000) as u32;
    self
      .cur_ring
      .iter()
      .zip(self.cur_stamp_ms.iter())
      .filter(|&(_, &stamp_ms)| now_ms.wrapping_sub(stamp_ms) < ttl_ms)
      .map(|(&value, _)| value)
      .min()
      .unwrap_or(u32::MAX)
  }

  fn base_min(&self, now_ms: u32) -> u32 {
    let ttl_ms = (BASE_SLOT_TTL_US / 1_000) as u32;
    self
      .base_ring
      .iter()
      .zip(self.base_stamp_ms.iter())
      .filter(|&(_, &stamp_ms)| now_ms.wrapping_sub(stamp_ms) < ttl_ms)
      .map(|(&value, _)| value)
      .min()
      .unwrap_or(u32::MAX)
  }
}
