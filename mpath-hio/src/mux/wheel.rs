use std::time::{Duration, Instant};

const LEVEL_CNT: usize = 4;
const SLOT_PER_LEVEL: usize = 64;
const BIT_PER_LEVEL: usize = 6;
const SLOT_MASK: u64 = SLOT_PER_LEVEL as u64 - 1;
const SLOT_CNT: usize = LEVEL_CNT * SLOT_PER_LEVEL;
/// Base tick resolution (125 µs): finer than `MUX_SPIN_FLOOR` (150 µs) so
/// normal spin/pacing/ACK timers land directly in Level 0.
const TICK_NS: u64 = 125_000;
const WHEEL_SPAN: u64 = 1u64 << (BIT_PER_LEVEL * LEVEL_CNT);
const SUB_TICK_BUCKET: u16 = SLOT_CNT as u16;
const UNLINKED: u16 = u16::MAX;
const NONE: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct SlotNode {
  sid: u64,
  deadline_ns: u64,
  bucket: u16,
  prev: u32,
  next: u32,
  next_free: u32,
}

#[derive(Clone, Copy)]
struct Expiration {
  level: usize,
  slot: usize,
  deadline: u64,
}

/// Zero-tombstone 4-level × 64-bit bitmap indexed timer wheel for [`super::HioMpMux`].
///
/// Every session owns a single stable `u32` slot id; `upsert`, `free_slot`,
/// `pop_expired`, and `next_deadline` run in O(1) without heap churn or tombstones.
pub struct MuxTimerWheel {
  base: Instant,
  now_ns: u64,
  elapsed_tick: u64,
  occupied: [u64; LEVEL_CNT],
  head_li: [u32; SLOT_CNT],
  tail_li: [u32; SLOT_CNT],
  sub_head: u32,
  sub_tail: u32,
  sub_min_ns: u64,
  sub_dirty: bool,
  free_head: u32,
  slot_li: Vec<SlotNode>,
}

impl MuxTimerWheel {
  #[must_use]
  pub fn new(base: Instant) -> Self {
    Self {
      base,
      now_ns: 0,
      elapsed_tick: 0,
      occupied: [0; LEVEL_CNT],
      head_li: [NONE; SLOT_CNT],
      tail_li: [NONE; SLOT_CNT],
      sub_head: NONE,
      sub_tail: NONE,
      sub_min_ns: u64::MAX,
      sub_dirty: false,
      free_head: NONE,
      slot_li: Vec::new(),
    }
  }

  /// Allocates one reusable timer slot bound to `sid`.
  pub fn alloc_slot(&mut self, sid: u64) -> u32 {
    if self.free_head != NONE {
      let id = self.free_head;
      let node = &mut self.slot_li[id as usize];
      self.free_head = node.next_free;
      node.sid = sid;
      node.deadline_ns = 0;
      node.bucket = UNLINKED;
      node.prev = NONE;
      node.next = NONE;
      node.next_free = NONE;
      return id;
    }
    let id = u32::try_from(self.slot_li.len()).expect("mux timer slot overflow");
    self.slot_li.push(SlotNode {
      sid,
      deadline_ns: 0,
      bucket: UNLINKED,
      prev: NONE,
      next: NONE,
      next_free: NONE,
    });
    id
  }

  /// Unlinks `slot_id` if armed and returns the slot to the free list.
  pub fn free_slot(&mut self, slot_id: u32) {
    let idx = slot_id as usize;
    if idx >= self.slot_li.len() {
      return;
    }
    self.unlink(slot_id);
    let node = &mut self.slot_li[idx];
    node.next_free = self.free_head;
    self.free_head = slot_id;
  }

  #[inline]
  fn rel_ns(&self, t: Instant) -> u64 {
    t.saturating_duration_since(self.base).as_nanos() as u64
  }

  #[inline]
  fn link_list_tail(slot_li: &mut [SlotNode], head: &mut u32, tail: &mut u32, id: u32) {
    let old_tail = *tail;
    let node = &mut slot_li[id as usize];
    node.prev = old_tail;
    node.next = NONE;
    if old_tail == NONE {
      *head = id;
    } else {
      slot_li[old_tail as usize].next = id;
    }
    *tail = id;
  }

  #[inline]
  fn unlink_from_list(slot_li: &mut [SlotNode], head: &mut u32, tail: &mut u32, id: u32) {
    let prev = slot_li[id as usize].prev;
    let next = slot_li[id as usize].next;
    if prev == NONE {
      *head = next;
    } else {
      slot_li[prev as usize].next = next;
    }
    if next == NONE {
      *tail = prev;
    } else {
      slot_li[next as usize].prev = prev;
    }
    let node = &mut slot_li[id as usize];
    node.prev = NONE;
    node.next = NONE;
    node.bucket = UNLINKED;
  }

  fn unlink(&mut self, id: u32) {
    let idx = id as usize;
    let bucket = self.slot_li[idx].bucket;
    if bucket == UNLINKED {
      return;
    }
    let d_ns = self.slot_li[idx].deadline_ns;
    if bucket == SUB_TICK_BUCKET {
      Self::unlink_from_list(
        &mut self.slot_li,
        &mut self.sub_head,
        &mut self.sub_tail,
        id,
      );
      if self.sub_head == NONE {
        self.sub_min_ns = u64::MAX;
        self.sub_dirty = false;
      } else if d_ns == self.sub_min_ns {
        self.sub_dirty = true;
      }
      return;
    }
    let flat = usize::from(bucket);
    Self::unlink_from_list(
      &mut self.slot_li,
      &mut self.head_li[flat],
      &mut self.tail_li[flat],
      id,
    );
    if self.head_li[flat] == NONE {
      let level = flat / SLOT_PER_LEVEL;
      let slot = flat % SLOT_PER_LEVEL;
      self.occupied[level] &= !(1u64 << slot);
    }
  }

  #[inline]
  fn link_sub(&mut self, id: u32, d_ns: u64) {
    self.slot_li[id as usize].bucket = SUB_TICK_BUCKET;
    Self::link_list_tail(
      &mut self.slot_li,
      &mut self.sub_head,
      &mut self.sub_tail,
      id,
    );
    self.sub_min_ns = self.sub_min_ns.min(d_ns);
  }

  fn recompute_sub_min(&mut self) {
    self.sub_dirty = false;
    let mut min_ns = u64::MAX;
    let mut cur = self.sub_head;
    while cur != NONE {
      let node = &self.slot_li[cur as usize];
      min_ns = min_ns.min(node.deadline_ns);
      cur = node.next;
    }
    self.sub_min_ns = min_ns;
  }

  #[inline]
  fn wheel_tick_for(&self, deadline_ns: u64) -> u64 {
    let min_tick = self.elapsed_tick.saturating_add(1);
    (deadline_ns / TICK_NS).max(min_tick)
  }

  #[inline]
  fn level_for(elapsed: u64, when: u64) -> usize {
    let masked = (elapsed ^ when) | SLOT_MASK;
    if masked >= WHEEL_SPAN {
      return LEVEL_CNT - 1;
    }
    (masked.ilog2() as usize) / BIT_PER_LEVEL
  }

  #[inline]
  fn slot_for(when: u64, level: usize) -> usize {
    ((when >> (level * BIT_PER_LEVEL)) & SLOT_MASK) as usize
  }

  fn insert_wheel(&mut self, id: u32, deadline_tick: u64) {
    let placed = deadline_tick.min(self.elapsed_tick.saturating_add(WHEEL_SPAN - 1));
    let level = Self::level_for(self.elapsed_tick, placed);
    let slot = Self::slot_for(placed, level);
    let flat = level * SLOT_PER_LEVEL + slot;
    self.slot_li[id as usize].bucket = flat as u16;
    Self::link_list_tail(
      &mut self.slot_li,
      &mut self.head_li[flat],
      &mut self.tail_li[flat],
      id,
    );
    self.occupied[level] |= 1u64 << slot;
  }

  /// Arms, updates, or clears the timer for `slot_id` in O(1).
  pub fn upsert(&mut self, slot_id: u32, desired: Option<Instant>, now: Instant) {
    let idx = slot_id as usize;
    if idx >= self.slot_li.len() {
      return;
    }
    let Some(at) = desired else {
      self.unlink(slot_id);
      return;
    };
    let d_ns = self.rel_ns(at);
    if self.slot_li[idx].bucket != UNLINKED && self.slot_li[idx].deadline_ns == d_ns {
      return;
    }
    self.unlink(slot_id);
    self.slot_li[idx].deadline_ns = d_ns;
    let base_now = self.now_ns.max(self.rel_ns(now));
    if d_ns.saturating_sub(base_now) < TICK_NS {
      self.link_sub(slot_id, d_ns);
    } else {
      let tick = self.wheel_tick_for(d_ns);
      self.insert_wheel(slot_id, tick);
    }
  }

  fn next_expiration(&self) -> Option<Expiration> {
    let mut best: Option<Expiration> = None;
    for level in 0..LEVEL_CNT {
      let mask = self.occupied[level];
      if mask == 0 {
        continue;
      }
      let shift = level * BIT_PER_LEVEL;
      let cur_slot = ((self.elapsed_tick >> shift) & SLOT_MASK) as u32;
      let start = (cur_slot + 1) & SLOT_MASK as u32;
      let offset = mask.rotate_right(start).trailing_zeros();
      let slot = ((start + offset) & SLOT_MASK as u32) as usize;
      let level_range = 1u64 << ((level + 1) * BIT_PER_LEVEL);
      let slot_range = 1u64 << shift;
      let level_start = self.elapsed_tick & !(level_range - 1);
      let mut deadline = level_start.saturating_add((slot as u64) * slot_range);
      if deadline <= self.elapsed_tick && level == LEVEL_CNT - 1 {
        deadline = deadline.saturating_add(level_range);
      }
      if best.is_none_or(|prev| deadline < prev.deadline) {
        best = Some(Expiration {
          level,
          slot,
          deadline,
        });
      }
    }
    best
  }

  /// Earliest armed deadline in O(1) (only walks sub-tick lane once after bulk cancel).
  pub fn next_deadline(&mut self) -> Option<Instant> {
    if self.sub_dirty {
      self.recompute_sub_min();
    }
    let wheel_ns = self
      .next_expiration()
      .map(|exp| exp.deadline.saturating_mul(TICK_NS));
    let sub_ns = (self.sub_head != NONE).then_some(self.sub_min_ns);
    let min_ns = match (wheel_ns, sub_ns) {
      (Some(a), Some(b)) => a.min(b),
      (a, b) => a.or(b)?,
    };
    Some(self.base + Duration::from_nanos(min_ns))
  }

  #[inline]
  fn detach_slot(&mut self, level: usize, slot: usize) -> u32 {
    let flat = level * SLOT_PER_LEVEL + slot;
    let head = self.head_li[flat];
    self.head_li[flat] = NONE;
    self.tail_li[flat] = NONE;
    self.occupied[level] &= !(1u64 << slot);
    head
  }

  fn drain_chain(&mut self, mut cur: u32, out_sid_li: &mut Vec<u64>) {
    while cur != NONE {
      let node = &mut self.slot_li[cur as usize];
      let next = node.next;
      let d_ns = node.deadline_ns;
      let sid = node.sid;
      node.prev = NONE;
      node.next = NONE;
      node.bucket = UNLINKED;
      if d_ns <= self.now_ns {
        out_sid_li.push(sid);
      } else if d_ns.saturating_sub(self.now_ns) < TICK_NS {
        self.link_sub(cur, d_ns);
      } else {
        let tick = self.wheel_tick_for(d_ns);
        self.insert_wheel(cur, tick);
      }
      cur = next;
    }
  }

  /// Advances the wheel clock to `now` and appends every expired `sid` into `out_sid_li`.
  pub fn pop_expired(&mut self, now: Instant, out_sid_li: &mut Vec<u64>) {
    out_sid_li.clear();
    if self.sub_dirty {
      self.recompute_sub_min();
    }
    let now_ns = self.rel_ns(now);
    let now_tick = now_ns / TICK_NS;
    if now_ns < self.sub_min_ns && now_tick <= self.elapsed_tick {
      self.now_ns = self.now_ns.max(now_ns);
      return;
    }
    self.now_ns = self.now_ns.max(now_ns);
    if self.sub_head != NONE && now_ns >= self.sub_min_ns {
      let chain = self.sub_head;
      self.sub_head = NONE;
      self.sub_tail = NONE;
      self.sub_min_ns = u64::MAX;
      self.sub_dirty = false;
      self.drain_chain(chain, out_sid_li);
    }
    if now_tick <= self.elapsed_tick {
      return;
    }
    if now_tick.saturating_sub(self.elapsed_tick) >= WHEEL_SPAN {
      let mut chain_li = [NONE; SLOT_CNT];
      let mut chain_cnt = 0usize;
      for level in 0..LEVEL_CNT {
        let mut mask = self.occupied[level];
        while mask != 0 {
          let slot = mask.trailing_zeros() as usize;
          mask &= mask - 1;
          chain_li[chain_cnt] = self.detach_slot(level, slot);
          chain_cnt += 1;
        }
      }
      self.elapsed_tick = now_tick;
      for &chain in &chain_li[..chain_cnt] {
        self.drain_chain(chain, out_sid_li);
      }
      return;
    }
    while let Some(exp) = self.next_expiration() {
      if exp.deadline > now_tick {
        break;
      }
      self.elapsed_tick = exp.deadline;
      let chain = self.detach_slot(exp.level, exp.slot);
      self.drain_chain(chain, out_sid_li);
    }
    self.elapsed_tick = now_tick;
  }
}
