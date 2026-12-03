use std::mem;

use ihash::HashMap;

use super::{SentBody, SentPacket};
use crate::{
  class::StreamClass,
  wire::{PacketKind, SackRange, seq_ahead},
};

/// Initial slot count allocated lazily once packets enter flight.
const INIT_CAP: usize = 64;
/// Ceiling on the flat ring window before spillover routes to `overflow`.
const MAX_RING_CAP: usize = 65_536;

/// One in-flight packet selected for deadline reinjection:
/// `(pkt_seq, kind, class, body, wire size)`.
type LostPacket = (u32, PacketKind, StreamClass, SentBody, u16);

/// O(1) circular in-flight tracker keyed by monotonic per-path `pkt_seq`.
#[derive(Default)]
pub struct FlightRing {
  slot_li: Vec<Option<(u32, SentPacket)>>,
  head_seq: u32,
  tail_seq: u32,
  ring_len: usize,
  overflow: HashMap<u32, SentPacket>,
  data_cnt: usize,
  handshake_cnt: usize,
}

impl FlightRing {
  #[must_use]
  pub fn new() -> Self {
    Self::default()
  }

  #[must_use]
  #[inline]
  pub fn len(&self) -> usize {
    self.ring_len + self.overflow.len()
  }

  #[must_use]
  #[inline]
  pub fn is_empty(&self) -> bool {
    self.ring_len == 0 && self.overflow.is_empty()
  }

  #[must_use]
  #[inline]
  pub const fn has_data(&self) -> bool {
    self.data_cnt > 0
  }

  #[must_use]
  #[inline]
  pub const fn has_handshake(&self) -> bool {
    self.handshake_cnt > 0
  }

  #[inline]
  fn dec_meta(&mut self, pkt: &SentPacket) {
    if pkt.kind == PacketKind::Data {
      self.data_cnt = self.data_cnt.saturating_sub(1);
    }
    if pkt.is_handshake() {
      self.handshake_cnt = self.handshake_cnt.saturating_sub(1);
    }
  }

  #[inline]
  fn inc_meta(&mut self, pkt: &SentPacket) {
    if pkt.kind == PacketKind::Data {
      self.data_cnt += 1;
    }
    if pkt.is_handshake() {
      self.handshake_cnt += 1;
    }
  }

  fn grow_to(&mut self, min_len: usize) {
    if self.slot_li.is_empty() {
      let cap = min_len.next_power_of_two().clamp(INIT_CAP, MAX_RING_CAP);
      self.slot_li.resize_with(cap, || None);
      return;
    }
    let mut cap = self.slot_li.len();
    while cap < min_len {
      cap *= 2;
    }
    let mask = cap - 1;
    let mut next = Vec::with_capacity(cap);
    next.resize_with(cap, || None);
    for (seq, pkt) in self.slot_li.drain(..).flatten() {
      next[(seq as usize) & mask] = Some((seq, pkt));
    }
    self.slot_li = next;
  }

  /// True when `overflow` has no out-of-window entries.
  #[must_use]
  #[inline]
  pub fn overflow_is_empty(&self) -> bool {
    self.overflow.is_empty()
  }

  /// Returns `(head_seq, tail_seq)` when active flat-ring entries exist.
  #[must_use]
  #[inline]
  pub const fn ring_span(&self) -> Option<(u32, u32)> {
    if self.ring_len > 0 {
      Some((self.head_seq, self.tail_seq))
    } else {
      None
    }
  }

  fn advance_head(&mut self) {
    if self.ring_len == 0 {
      self.tail_seq = self.head_seq;
      return;
    }
    let mask = self.slot_li.len() - 1;
    while seq_ahead(self.tail_seq, self.head_seq) {
      if self.slot_li[(self.head_seq as usize) & mask]
        .as_ref()
        .is_some_and(|(s, _)| *s == self.head_seq)
      {
        break;
      }
      self.head_seq = self.head_seq.wrapping_add(1);
    }
  }

  #[inline]
  fn in_ring_span(&self, seq: u32) -> bool {
    self.ring_len > 0
      && (seq == self.head_seq || seq_ahead(seq, self.head_seq))
      && seq_ahead(self.tail_seq, seq)
  }

  /// Inserts one tracked in-flight packet.
  pub fn insert(&mut self, seq: u32, pkt: SentPacket) {
    self.inc_meta(&pkt);
    if pkt.is_seq_reused() {
      if self.in_ring_span(seq) {
        let mask = self.slot_li.len() - 1;
        let idx = (seq as usize) & mask;
        if self.slot_li[idx]
          .as_ref()
          .is_some_and(|(stored, _)| *stored == seq)
          && let Some((_, removed)) = self.slot_li[idx].take()
        {
          self.ring_len -= 1;
          self.dec_meta(&removed);
          self.advance_head();
        }
      }
      if let Some(old) = self.overflow.insert(seq, pkt) {
        self.dec_meta(&old);
      }
      return;
    }
    if self.ring_len == 0 {
      if self.slot_li.is_empty() {
        self.grow_to(INIT_CAP);
      }
      self.head_seq = seq;
      self.tail_seq = seq.wrapping_add(1);
      let mask = self.slot_li.len() - 1;
      self.slot_li[(seq as usize) & mask] = Some((seq, pkt));
      self.ring_len = 1;
      return;
    }
    if seq_ahead(self.head_seq, seq) {
      if let Some(old) = self.overflow.insert(seq, pkt) {
        self.dec_meta(&old);
      }
      return;
    }
    let delta = seq.wrapping_sub(self.head_seq) as usize;
    if delta >= MAX_RING_CAP {
      if let Some(old) = self.overflow.insert(seq, pkt) {
        self.dec_meta(&old);
      }
      return;
    }
    if delta >= self.slot_li.len() {
      self.grow_to(delta + 1);
    }
    let mask = self.slot_li.len() - 1;
    let slot = &mut self.slot_li[(seq as usize) & mask];
    match slot.replace((seq, pkt)) {
      Some((_, old)) => self.dec_meta(&old),
      None => self.ring_len += 1,
    }
    if seq == self.tail_seq || seq_ahead(seq, self.tail_seq) {
      self.tail_seq = seq.wrapping_add(1);
    }
  }

  /// Looks up an in-flight packet by wire sequence number in O(1).
  #[must_use]
  #[inline]
  pub fn get(&self, seq: u32) -> Option<&SentPacket> {
    if self.in_ring_span(seq) {
      let mask = self.slot_li.len() - 1;
      if let Some((stored, pkt)) = &self.slot_li[(seq as usize) & mask]
        && *stored == seq
      {
        return Some(pkt);
      }
    }
    self.overflow.get(&seq)
  }

  /// Removes and returns one flat-ring entry by sequence number in O(1), ignoring `overflow`.
  #[inline]
  pub fn remove_ring(&mut self, seq: u32) -> Option<SentPacket> {
    if !self.in_ring_span(seq) {
      return None;
    }
    let mask = self.slot_li.len() - 1;
    let idx = (seq as usize) & mask;
    if self.slot_li[idx]
      .as_ref()
      .is_some_and(|(stored, _)| *stored == seq)
    {
      let (_, pkt) = self.slot_li[idx].take()?;
      self.ring_len -= 1;
      self.dec_meta(&pkt);
      self.advance_head();
      return Some(pkt);
    }
    None
  }

  /// Drains `overflow` entries covered by any `sack_li` range.
  pub fn drain_overflow_sack(
    &mut self,
    sack_li: &[SackRange],
    mut on_acked: impl FnMut(u32, &SentPacket),
  ) {
    if self.overflow.is_empty() || sack_li.is_empty() {
      return;
    }
    let mut data_dec = 0usize;
    let mut hs_dec = 0usize;
    self.overflow.retain(|&seq, pkt| {
      let covered = sack_li
        .iter()
        .any(|r| r.len > 0 && seq.wrapping_sub(r.start) < u32::from(r.len));
      if covered {
        if pkt.kind == PacketKind::Data {
          data_dec += 1;
        }
        if pkt.is_handshake() {
          hs_dec += 1;
        }
        on_acked(seq, pkt);
        false
      } else {
        true
      }
    });
    self.data_cnt = self.data_cnt.saturating_sub(data_dec);
    self.handshake_cnt = self.handshake_cnt.saturating_sub(hs_dec);
  }

  /// Removes and returns one in-flight packet in O(1).
  #[inline]
  pub fn remove(&mut self, seq: u32) -> Option<SentPacket> {
    if self.in_ring_span(seq) {
      let mask = self.slot_li.len() - 1;
      let idx = (seq as usize) & mask;
      if self.slot_li[idx]
        .as_ref()
        .is_some_and(|(stored, _)| *stored == seq)
      {
        let (_, pkt) = self.slot_li[idx].take()?;
        self.ring_len -= 1;
        self.dec_meta(&pkt);
        self.advance_head();
        return Some(pkt);
      }
    }
    let pkt = self.overflow.remove(&seq)?;
    self.dec_meta(&pkt);
    Some(pkt)
  }

  /// Drains all in-flight packets strictly below cumulative `una` (including `overflow`).
  pub fn drain_below(&mut self, una: u32, mut on_acked: impl FnMut(u32, &SentPacket)) {
    while self.ring_len > 0 && seq_ahead(una, self.head_seq) {
      let seq = self.head_seq;
      let mask = self.slot_li.len() - 1;
      self.head_seq = seq.wrapping_add(1);
      if let Some((stored, pkt)) = self.slot_li[(seq as usize) & mask].take() {
        self.ring_len -= 1;
        self.dec_meta(&pkt);
        on_acked(stored, &pkt);
      }
    }
    self.advance_head();

    if !self.overflow.is_empty() {
      let mut data_dec = 0usize;
      let mut hs_dec = 0usize;
      self.overflow.retain(|&seq, pkt| {
        if seq_ahead(una, seq) {
          if pkt.kind == PacketKind::Data {
            data_dec += 1;
          }
          if pkt.is_handshake() {
            hs_dec += 1;
          }
          on_acked(seq, pkt);
          false
        } else {
          true
        }
      });
      self.data_cnt = self.data_cnt.saturating_sub(data_dec);
      self.handshake_cnt = self.handshake_cnt.saturating_sub(hs_dec);
    }
  }

  /// Earliest in-flight packet `(seq, pkt)` for O(1) timer queries when `overflow` is empty.
  #[must_use]
  pub fn oldest_entry(&self) -> Option<(u32, &SentPacket)> {
    let mut best = if self.ring_len > 0 {
      let mask = self.slot_li.len() - 1;
      self.slot_li[(self.head_seq as usize) & mask]
        .as_ref()
        .map(|(s, p)| (*s, p))
    } else {
      None
    };
    if self.overflow.is_empty() {
      return best;
    }
    for (&seq, pkt) in &self.overflow {
      if best.is_none_or(|(_, cur)| pkt.sent_ns < cur.sent_ns) {
        best = Some((seq, pkt));
      }
    }
    best
  }

  /// Earliest non-handshake in-flight packet `(seq, pkt)` for PTO and staleness checks.
  #[must_use]
  pub fn oldest_non_handshake_entry(&self) -> Option<(u32, &SentPacket)> {
    if !self.has_handshake() {
      return self.oldest_entry();
    }
    let mut best: Option<(u32, &SentPacket)> = None;
    if self.ring_len > 0 {
      let mask = self.slot_li.len() - 1;
      let mut seq = self.head_seq;
      while seq_ahead(self.tail_seq, seq) {
        if let Some((stored, pkt)) = &self.slot_li[(seq as usize) & mask]
          && !pkt.is_handshake()
        {
          best = Some((*stored, pkt));
          break;
        }
        seq = seq.wrapping_add(1);
      }
    }
    if !self.overflow.is_empty() {
      for (&seq, pkt) in &self.overflow {
        if !pkt.is_handshake() && best.is_none_or(|(_, cur)| pkt.sent_ns < cur.sent_ns) {
          best = Some((seq, pkt));
        }
      }
    }
    best
  }

  /// Collects up to `out.len()` PTO-expired non-handshake seqs, oldest first,
  /// returning `(count, persistent_loss)`. Stops early once the first
  /// non-expired packet is reached or enough victims are queued.
  pub fn collect_pto_victims(
    &self,
    now_ns: u64,
    pto_high_ns: u64,
    pto_smooth_ns: u64,
    out: &mut [u32],
  ) -> (usize, bool) {
    let min_pto_ns = pto_high_ns.min(pto_smooth_ns);
    let mut cnt = 0usize;
    let mut expired_total = 0usize;

    if self.ring_len > 0 {
      let mask = self.slot_li.len() - 1;
      let mut seq = self.head_seq;
      while seq_ahead(self.tail_seq, seq) {
        if let Some((stored, pkt)) = &self.slot_li[(seq as usize) & mask]
          && !pkt.is_handshake()
        {
          let elapsed = now_ns.saturating_sub(pkt.sent_ns);
          let pto = if pkt.class.lane_high() {
            pto_high_ns
          } else {
            pto_smooth_ns
          };
          if elapsed >= pto {
            if cnt < out.len() {
              out[cnt] = *stored;
              cnt += 1;
            }
            expired_total += 1;
            if expired_total >= 4 && cnt >= out.len() && self.overflow.is_empty() {
              return (cnt, true);
            }
          } else if elapsed < min_pto_ns {
            break;
          }
        }
        seq = seq.wrapping_add(1);
      }
    }

    if !self.overflow.is_empty() {
      let mut ov_victims: [(u64, u32); 32] = [(0, 0); 32];
      let mut ov_cnt = 0usize;
      for (&seq, pkt) in &self.overflow {
        if pkt.is_handshake() {
          continue;
        }
        let pto = if pkt.class.lane_high() {
          pto_high_ns
        } else {
          pto_smooth_ns
        };
        if now_ns.saturating_sub(pkt.sent_ns) >= pto {
          expired_total += 1;
          if ov_cnt < ov_victims.len() {
            ov_victims[ov_cnt] = (pkt.sent_ns, seq);
            ov_cnt += 1;
          }
        }
      }
      if ov_cnt > 1 {
        ov_victims[..ov_cnt].sort_unstable_by_key(|&(at, _)| at);
      }
      for &(_, seq) in &ov_victims[..ov_cnt] {
        if cnt < out.len() {
          out[cnt] = seq;
          cnt += 1;
        }
      }
    }

    (cnt, expired_total >= 4)
  }

  /// Drains all non-handshake in-flight packets (used on fast path failure).
  pub fn drain_non_handshake(&mut self, mut f: impl FnMut(u32, SentPacket)) {
    if self.ring_len > 0 {
      let mask = self.slot_li.len() - 1;
      let mut seq = self.head_seq;
      while seq_ahead(self.tail_seq, seq) {
        let idx = (seq as usize) & mask;
        if self.slot_li[idx]
          .as_ref()
          .is_some_and(|(_, pkt)| !pkt.is_handshake())
          && let Some((stored, removed)) = self.slot_li[idx].take()
        {
          self.ring_len -= 1;
          self.dec_meta(&removed);
          f(stored, removed);
        }
        seq = seq.wrapping_add(1);
      }
      self.advance_head();
    }
    if !self.overflow.is_empty() {
      for (seq, pkt) in mem::take(&mut self.overflow) {
        if pkt.is_handshake() {
          self.overflow.insert(seq, pkt);
        } else {
          self.dec_meta(&pkt);
          f(seq, pkt);
        }
      }
    }
  }

  /// Marks and returns the oldest non-handshake data packet exceeding `threshold_ns`
  /// without removing it from flight (for non-destructive deadline reinjection).
  pub fn take_deadline_victim(&mut self, now_ns: u64, threshold_ns: u64) -> Option<LostPacket> {
    if self.data_cnt == 0 {
      return None;
    }
    if self.ring_len > 0 {
      let mask = self.slot_li.len() - 1;
      let mut seq = self.head_seq;
      while seq_ahead(self.tail_seq, seq) {
        let idx = (seq as usize) & mask;
        if let Some((stored, pkt)) = &mut self.slot_li[idx] {
          let elapsed = now_ns.saturating_sub(pkt.sent_ns);
          if elapsed < threshold_ns {
            break;
          }
          if pkt.kind == PacketKind::Data && !pkt.is_handshake() && !pkt.is_deadline_cloned() {
            pkt.mark_deadline_cloned();
            return Some((*stored, pkt.kind, pkt.class, pkt.body.clone(), pkt.size));
          }
        }
        seq = seq.wrapping_add(1);
      }
    }
    let mut oldest_seq: Option<(u64, u32)> = None;
    for (&seq, pkt) in &self.overflow {
      if pkt.kind == PacketKind::Data
        && !pkt.is_handshake()
        && !pkt.is_deadline_cloned()
        && now_ns.saturating_sub(pkt.sent_ns) >= threshold_ns
        && oldest_seq.is_none_or(|(best_ns, _)| pkt.sent_ns < best_ns)
      {
        oldest_seq = Some((pkt.sent_ns, seq));
      }
    }
    if let Some((_, seq)) = oldest_seq
      && let Some(pkt) = self.overflow.get_mut(&seq)
    {
      pkt.mark_deadline_cloned();
      return Some((seq, pkt.kind, pkt.class, pkt.body.clone(), pkt.size));
    }
    None
  }

  /// Drops every handshake flight packet in O(1) when already cleared.
  pub fn drop_handshake(&mut self) {
    if self.handshake_cnt == 0 {
      return;
    }
    if self.ring_len > 0 {
      let mask = self.slot_li.len() - 1;
      let mut seq = self.head_seq;
      while seq_ahead(self.tail_seq, seq) {
        let idx = (seq as usize) & mask;
        if self.slot_li[idx]
          .as_ref()
          .is_some_and(|(_, pkt)| pkt.is_handshake())
          && let Some((_, removed)) = self.slot_li[idx].take()
        {
          self.ring_len -= 1;
          self.dec_meta(&removed);
        }
        seq = seq.wrapping_add(1);
      }
      self.advance_head();
    }
    if !self.overflow.is_empty() && self.handshake_cnt > 0 {
      let mut d = 0usize;
      let mut h = 0usize;
      self.overflow.retain(|_, pkt| {
        if pkt.is_handshake() {
          if pkt.kind == PacketKind::Data {
            d += 1;
          }
          h += 1;
          false
        } else {
          true
        }
      });
      self.data_cnt = self.data_cnt.saturating_sub(d);
      self.handshake_cnt = self.handshake_cnt.saturating_sub(h);
    }
  }

  /// Total wire bytes currently tracked in flight (diagnostics / tests).
  #[must_use]
  pub fn total_byte(&self) -> u64 {
    let mut sum = 0u64;
    if self.ring_len > 0 {
      let mask = self.slot_li.len() - 1;
      let mut seq = self.head_seq;
      while seq_ahead(self.tail_seq, seq) {
        if let Some((_, pkt)) = &self.slot_li[(seq as usize) & mask] {
          sum += u64::from(pkt.size);
        }
        seq = seq.wrapping_add(1);
      }
    }
    for pkt in self.overflow.values() {
      sum += u64::from(pkt.size);
    }
    sum
  }

  /// `(min_seq, max_seq)` across tracked flight entries for diagnostics.
  #[must_use]
  pub fn seq_bounds(&self) -> (u32, u32) {
    let mut min_s: Option<u32> = None;
    let mut max_s: Option<u32> = None;
    if self.ring_len > 0 {
      let last_s = self.tail_seq.wrapping_sub(1);
      min_s = Some(self.head_seq);
      max_s = Some(last_s);
    }
    for &seq in self.overflow.keys() {
      min_s = Some(min_s.map_or(seq, |m| m.min(seq)));
      max_s = Some(max_s.map_or(seq, |m| m.max(seq)));
    }
    (min_s.unwrap_or(0), max_s.unwrap_or(0))
  }
}
