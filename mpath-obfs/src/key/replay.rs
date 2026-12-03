use super::{REPLAY_CTR_MASK, SENDER_SEQ_BITS, SENDER_SEQ_MASK};

/// Width of the RFC 6479 sliding replay bitmap.
pub const REPLAY_WIN_BITS: u32 = 2048;
const REPLAY_WIN_WORD_CNT: usize = (REPLAY_WIN_BITS / 64) as usize;
/// Default sender slots for a link that only ever hears one peer.
const REPLAY_SLOT_MIN: usize = 8;
/// Hard ceiling keeps the index slot id (and its memory) bounded.
const REPLAY_SLOT_MAX: usize = 256;
const REPLAY_INDEX_EMPTY: u16 = u16::MAX;

/// RFC 6479 2048-bit sliding anti-replay bitmap for monotonic `63`-bit counters.
///
/// A 2048-packet window absorbs the reordering a 44-segment GRO batch, multipath
/// jitter and a 1 Gbps+ path can produce without dropping legitimate packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplayWindow {
  max_ctr: u64,
  bitmap: [u64; REPLAY_WIN_WORD_CNT],
  init: bool,
}

impl Default for ReplayWindow {
  fn default() -> Self {
    Self::new()
  }
}

impl ReplayWindow {
  #[must_use]
  pub const fn new() -> Self {
    Self {
      max_ctr: 0,
      bitmap: [0; REPLAY_WIN_WORD_CNT],
      init: false,
    }
  }

  /// Returns whether `ctr` is fresh without mutating the window, so a stale
  /// replay can be rejected before paying for AEAD verification.
  #[must_use]
  #[inline]
  pub fn peek_fresh(&self, ctr: u64) -> bool {
    let ctr = ctr & REPLAY_CTR_MASK;
    if !self.init {
      return true;
    }
    if ctr > self.max_ctr {
      return true;
    }
    let diff = self.max_ctr - ctr;
    if diff >= u64::from(REPLAY_WIN_BITS) {
      return false;
    }
    let idx = (diff / 64) as usize;
    (self.bitmap[idx] & (1u64 << (diff % 64))) == 0
  }

  /// Commits a counter that passed [`Self::peek_fresh`] into the sliding bitmap.
  #[inline]
  pub fn commit(&mut self, ctr: u64) {
    let ctr = ctr & REPLAY_CTR_MASK;
    if !self.init {
      self.init = true;
      self.max_ctr = ctr;
      self.bitmap = [0; REPLAY_WIN_WORD_CNT];
      self.bitmap[0] = 1;
      return;
    }
    if ctr > self.max_ctr {
      let diff = ctr - self.max_ctr;
      if diff >= u64::from(REPLAY_WIN_BITS) {
        self.bitmap.fill(0);
      } else {
        let shift = diff as usize;
        let word = shift / 64;
        let bit = (shift % 64) as u32;
        if bit == 0 {
          for idx in (word..REPLAY_WIN_WORD_CNT).rev() {
            self.bitmap[idx] = self.bitmap[idx - word];
          }
        } else {
          for idx in (word..REPLAY_WIN_WORD_CNT).rev() {
            let hi = self.bitmap[idx - word];
            let lo = if idx > word {
              self.bitmap[idx - word - 1]
            } else {
              0
            };
            self.bitmap[idx] = (hi << bit) | (lo >> (64 - bit));
          }
        }
        self.bitmap[..word].fill(0);
      }
      self.max_ctr = ctr;
      self.bitmap[0] |= 1;
      return;
    }
    let diff = self.max_ctr - ctr;
    if diff < u64::from(REPLAY_WIN_BITS) {
      self.bitmap[(diff / 64) as usize] |= 1u64 << (diff % 64);
    }
  }

  /// Accepts `ctr` only if fresh and updates the bitmap in one step.
  #[inline]
  pub fn check_and_accept(&mut self, ctr: u64) -> bool {
    if !self.peek_fresh(ctr) {
      return false;
    }
    self.commit(ctr);
    true
  }
}

#[derive(Clone, Copy, Debug)]
struct ReplaySlot {
  sender_id: u32,
  last_tick: u64,
  win: ReplayWindow,
}

/// Multi-sender sliding anti-replay table with a configurable sender capacity
/// (`23`-bit `sender_id` in bits `[62..40]` and `40`-bit sequence in `[39..0]`)
/// with LRU eviction so active paths are never displaced by stale probes.
#[derive(Clone, Debug)]
pub struct ReplayTable {
  slot_li: Vec<Option<ReplaySlot>>,
  /// `slot_li` index, or [`REPLAY_INDEX_EMPTY`]; keyed by a hash of `sender_id`
  /// so the per-packet lookup stays O(1).
  index: Vec<u16>,
  tick: u64,
}

impl Default for ReplayTable {
  fn default() -> Self {
    Self::new()
  }
}

impl ReplayTable {
  #[must_use]
  pub fn new() -> Self {
    Self::with_capacity(REPLAY_SLOT_MIN)
  }

  /// Builds a table with room for at least `sender_cnt` concurrent senders.
  /// A server that starts small can grow on demand up to the hard ceiling.
  #[must_use]
  pub fn with_capacity(sender_cnt: usize) -> Self {
    let slot_cnt = sender_cnt.clamp(1, REPLAY_SLOT_MAX).next_power_of_two();
    Self {
      slot_li: vec![None; slot_cnt],
      index: vec![REPLAY_INDEX_EMPTY; slot_cnt * 2],
      tick: 0,
    }
  }

  #[inline]
  fn bucket(sender_id: u32, len: usize) -> usize {
    (sender_id.wrapping_mul(0x9E37_79B1) >> 16) as usize & (len - 1)
  }

  #[inline]
  fn index_get(&self, idx: usize) -> Option<usize> {
    let slot = self.index[idx];
    (slot != REPLAY_INDEX_EMPTY).then_some(usize::from(slot))
  }

  #[inline]
  fn find_slot(&self, sender_id: u32) -> Option<usize> {
    let mut idx = Self::bucket(sender_id, self.index.len());
    for _ in 0..self.index.len() {
      let slot_idx = self.index_get(idx)?;
      if self.slot_li[slot_idx]
        .as_ref()
        .is_some_and(|slot| slot.sender_id == sender_id)
      {
        return Some(slot_idx);
      }
      idx = (idx + 1) & (self.index.len() - 1);
    }
    None
  }

  fn index_insert(&mut self, slot_idx: usize, sender_id: u32) {
    let mut idx = Self::bucket(sender_id, self.index.len());
    while self.index_get(idx).is_some() {
      idx = (idx + 1) & (self.index.len() - 1);
    }
    self.index[idx] = slot_idx as u16;
  }

  fn rebuild_index(&mut self) {
    self.index.fill(REPLAY_INDEX_EMPTY);
    for slot_idx in 0..self.slot_li.len() {
      if let Some(slot) = self.slot_li[slot_idx] {
        self.index_insert(slot_idx, slot.sender_id);
      }
    }
  }

  /// Doubles the slot capacity, rehashing the live senders and returning the
  /// first free slot. `None` at the hard ceiling, where [`Self::commit`] falls
  /// back to LRU eviction.
  fn grow(&mut self) -> Option<usize> {
    if self.slot_li.len() >= REPLAY_SLOT_MAX {
      return None;
    }
    let mut next = Self::with_capacity(self.slot_li.len() * 2);
    next.tick = self.tick;
    let mut dst_idx = 0usize;
    for slot in self.slot_li.iter().flatten() {
      next.slot_li[dst_idx] = Some(*slot);
      next.index_insert(dst_idx, slot.sender_id);
      dst_idx += 1;
    }
    let free = (dst_idx < next.slot_li.len()).then_some(dst_idx)?;
    *self = next;
    Some(free)
  }

  /// Returns whether `ctr` looks fresh for its `sender_id` without committing.
  #[must_use]
  #[inline]
  pub fn peek_fresh(&self, ctr: u64) -> bool {
    let masked = ctr & REPLAY_CTR_MASK;
    let sender_id = (masked >> SENDER_SEQ_BITS) as u32;
    let seq = masked & SENDER_SEQ_MASK;
    self
      .find_slot(sender_id)
      .and_then(|idx| self.slot_li[idx].as_ref())
      .is_none_or(|slot| slot.win.peek_fresh(seq))
  }

  /// Commits a counter that passed [`Self::peek_fresh`], inserting a slot when needed.
  #[inline]
  pub fn commit(&mut self, ctr: u64) {
    let masked = ctr & REPLAY_CTR_MASK;
    let sender_id = (masked >> SENDER_SEQ_BITS) as u32;
    let seq = masked & SENDER_SEQ_MASK;
    self.tick = self.tick.wrapping_add(1);

    if let Some(idx) = self.find_slot(sender_id)
      && let Some(slot) = self.slot_li[idx].as_mut()
    {
      slot.last_tick = self.tick;
      slot.win.commit(seq);
      return;
    }

    let insert_idx = if let Some(idx) = self.slot_li.iter().position(Option::is_none) {
      idx
    } else if let Some(idx) = self.grow() {
      idx
    } else {
      let oldest = self
        .slot_li
        .iter()
        .enumerate()
        .filter_map(|(idx, slot)| slot.as_ref().map(|slot| (idx, slot.last_tick)))
        .min_by_key(|&(_, tick)| tick)
        .map_or(0, |(idx, _)| idx);
      self.slot_li[oldest] = None;
      self.rebuild_index();
      oldest
    };
    let mut win = ReplayWindow::new();
    win.commit(seq);
    self.slot_li[insert_idx] = Some(ReplaySlot {
      sender_id,
      last_tick: self.tick,
      win,
    });
    self.index_insert(insert_idx, sender_id);
  }

  /// Accepts `ctr` only if strictly fresh inside the matching `sender_id` window.
  #[inline]
  pub fn check_and_accept(&mut self, ctr: u64) -> bool {
    if !self.peek_fresh(ctr) {
      return false;
    }
    self.commit(ctr);
    true
  }
}

pub(crate) trait ReplayChecker {
  fn peek_fresh(&self, ctr: u64) -> bool;

  fn commit(&mut self, ctr: u64);
}

impl ReplayChecker for ReplayWindow {
  #[inline]
  fn peek_fresh(&self, ctr: u64) -> bool {
    Self::peek_fresh(self, ctr)
  }

  #[inline]
  fn commit(&mut self, ctr: u64) {
    Self::commit(self, ctr);
  }
}

impl ReplayChecker for ReplayTable {
  #[inline]
  fn peek_fresh(&self, ctr: u64) -> bool {
    Self::peek_fresh(self, ctr)
  }

  #[inline]
  fn commit(&mut self, ctr: u64) {
    Self::commit(self, ctr);
  }
}
