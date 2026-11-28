use std::collections::VecDeque;

use crate::wire::{AckFrame, SACK_MAX, SackRange, seq_ahead};

/// 4096-bit sliding bitmap window (`64 * 64` bits) above `una`.
const WORDS: usize = 64;
const CAP: u32 = (WORDS as u32) * 64;
const OVERFLOW_RANGE_CAP: usize = 512;

/// Unified O(1) receive scoreboard combining cumulative `una`, out-of-order
/// SACK bits, and retired `SkipSeq` holes into one zero-allocation structure.
pub struct RecvBitmap {
  una: u32,
  highest_end: u32,
  words: [u64; WORDS],
  ooo_cnt: u32,
  hole_epoch: u32,
  overflow: VecDeque<(u32, u32)>,
}

impl Default for RecvBitmap {
  fn default() -> Self {
    Self {
      una: 0,
      highest_end: 0,
      words: [0u64; WORDS],
      ooo_cnt: 0,
      hole_epoch: 0,
      overflow: VecDeque::new(),
    }
  }
}

impl RecvBitmap {
  #[must_use]
  #[inline]
  pub const fn una(&self) -> u32 {
    self.una
  }

  #[must_use]
  #[inline]
  pub fn has_ooo(&self) -> bool {
    self.ooo_cnt > 0 || !self.overflow.is_empty()
  }

  #[must_use]
  #[inline]
  pub const fn hole_epoch(&self) -> u32 {
    self.hole_epoch
  }

  #[inline]
  fn bit_get(&self, seq: u32) -> bool {
    let w = ((seq as usize) >> 6) & (WORDS - 1);
    ((self.words[w] >> (seq & 63)) & 1) != 0
  }

  #[inline]
  fn bit_set_unchecked(&mut self, seq: u32) {
    let w = ((seq as usize) >> 6) & (WORDS - 1);
    self.words[w] |= 1u64 << (seq & 63);
  }

  #[inline]
  fn aligned_word(&self, k: usize) -> u64 {
    let base_w = ((self.una as usize) >> 6) & (WORDS - 1);
    let base_bit = self.una & 63;
    let w0 = (base_w + k) & (WORDS - 1);
    if base_bit == 0 {
      self.words[w0]
    } else {
      let w1 = (w0 + 1) & (WORDS - 1);
      (self.words[w0] >> base_bit) | (self.words[w1] << (64 - base_bit))
    }
  }

  fn absorb_contiguous(&mut self) {
    loop {
      while self.ooo_cnt > 0 {
        let w = ((self.una as usize) >> 6) & (WORDS - 1);
        let off = self.una & 63;
        let avail = self.words[w] >> off;
        let ones = avail.trailing_ones().min(64 - off);
        if ones == 0 {
          break;
        }
        let mask = if ones == 64 {
          u64::MAX
        } else {
          ((1u64 << ones) - 1) << off
        };
        self.words[w] &= !mask;
        self.ooo_cnt = self.ooo_cnt.saturating_sub(ones);
        self.una = self.una.wrapping_add(ones);
        if seq_ahead(self.una, self.highest_end) {
          self.highest_end = self.una;
        }
      }

      if self.overflow.is_empty() {
        return;
      }
      let mut pulled_una = false;
      while let Some(&(s, e)) = self.overflow.front() {
        let sr = s.wrapping_sub(self.una);
        if sr >= CAP {
          break;
        }
        if sr == 0 {
          pulled_una = true;
        }
        let take = e.wrapping_sub(s).min(CAP - sr);
        for off in 0..take {
          let seq = s.wrapping_add(off);
          if !self.bit_get(seq) {
            self.bit_set_unchecked(seq);
            self.ooo_cnt += 1;
          }
        }
        if s.wrapping_add(take) == e {
          self.overflow.pop_front();
        } else {
          self.overflow[0].0 = s.wrapping_add(take);
          break;
        }
      }
      if !pulled_una {
        return;
      }
    }
  }

  fn insert_overflow(&mut self, seq: u32) -> bool {
    let seq_r = seq.wrapping_sub(self.una);
    let mut start_r = seq_r;
    let mut end_r = seq_r.saturating_add(1);
    let mut idx = self.overflow.partition_point(|&(ps, pe)| {
      let ps_r = ps.wrapping_sub(self.una);
      ps_r.saturating_add(pe.wrapping_sub(ps)) <= seq_r
    });
    let mut merged_prev = false;
    if idx > 0 {
      let (ps, pe) = self.overflow[idx - 1];
      let ps_r = ps.wrapping_sub(self.una);
      let pe_r = ps_r.saturating_add(pe.wrapping_sub(ps));
      if seq_r >= ps_r && end_r <= pe_r {
        return false;
      }
      if seq_r <= pe_r {
        start_r = ps_r;
        end_r = end_r.max(pe_r);
        self.overflow.remove(idx - 1);
        idx -= 1;
        merged_prev = true;
      }
    }
    let mut merged_next = false;
    if let Some(&(ns, ne)) = self.overflow.get(idx) {
      let ns_r = ns.wrapping_sub(self.una);
      let ne_r = ns_r.saturating_add(ne.wrapping_sub(ns));
      if seq_r >= ns_r && end_r <= ne_r {
        return false;
      }
      if ns_r <= end_r {
        start_r = start_r.min(ns_r);
        end_r = end_r.max(ne_r);
        self.overflow.remove(idx);
        merged_next = true;
      }
    }
    if self.overflow.len() >= OVERFLOW_RANGE_CAP {
      return false;
    }
    if !merged_prev && !merged_next {
      self.hole_epoch = self.hole_epoch.wrapping_add(1);
    }
    self.overflow.insert(
      idx,
      (self.una.wrapping_add(start_r), self.una.wrapping_add(end_r)),
    );
    true
  }

  /// Records a received packet or `SkipSeq` retirement; returns `true` when novel.
  pub fn record(&mut self, seq: u32) -> bool {
    if seq == self.una {
      self.una = self.una.wrapping_add(1);
      if seq_ahead(self.una, self.highest_end) {
        self.highest_end = self.una;
      }
      self.absorb_contiguous();
      return true;
    }
    if !seq_ahead(seq, self.una) {
      return false;
    }
    let delta = seq.wrapping_sub(self.una);
    let end = seq.wrapping_add(1);
    if delta < CAP {
      if self.bit_get(seq) {
        return false;
      }
      let prev_set = delta > 1 && self.bit_get(seq.wrapping_sub(1));
      let next_set = if delta + 1 < CAP {
        self.bit_get(seq.wrapping_add(1))
      } else {
        self
          .overflow
          .front()
          .is_some_and(|&(s, _)| s == self.una.wrapping_add(CAP))
      };
      if !prev_set && !next_set {
        self.hole_epoch = self.hole_epoch.wrapping_add(1);
      }
      self.bit_set_unchecked(seq);
      self.ooo_cnt += 1;
      if seq_ahead(end, self.highest_end) {
        self.highest_end = end;
      }
      true
    } else {
      let novel = self.insert_overflow(seq);
      if novel && seq_ahead(end, self.highest_end) {
        self.highest_end = end;
      }
      novel
    }
  }

  /// Discards every scoreboard entry at or below `seq` and resumes at `seq + 1`.
  ///
  /// Used only when a handshake completes: retransmitted `HelloAck` frames may
  /// carry a fresh wire sequence, and those control-only gaps must not wedge
  /// the cumulative `una` below the first data packet.
  pub(crate) fn skip_through(&mut self, seq: u32) {
    if !seq_ahead(seq, self.una) {
      return;
    }
    self.una = seq.wrapping_add(1);
    self.words = [0u64; WORDS];
    self.ooo_cnt = 0;
    self.overflow.clear();
    if seq_ahead(self.una, self.highest_end) {
      self.highest_end = self.una;
    }
    self.hole_epoch = self.hole_epoch.wrapping_add(1);
  }

  /// O(1) 64-bit SNACK gap bitmap relative to `una` respecting `reorder_pkt`.
  #[must_use]
  #[inline]
  pub fn gap_bitmap(&self, reorder_pkt: u32) -> u64 {
    if !self.has_ooo() {
      return 0;
    }
    let span = self.highest_end.wrapping_sub(self.una);
    if span <= reorder_pkt {
      return 0;
    }
    let eligible = (span - reorder_pkt).min(64);
    let present = self.aligned_word(0);
    let mask = if eligible == 64 {
      u64::MAX
    } else {
      (1u64 << eligible) - 1
    };
    (!present) & mask
  }

  /// Populates SACK ranges, `gap_bitmap`, and up to `hole_max` overflow NACKs in one pass.
  pub fn fill_ack(&self, ack: &mut AckFrame, reorder_pkt: u32, hole_max: usize) {
    if !self.has_ooo() {
      ack.gap_bitmap = 0;
      return;
    }
    ack.gap_bitmap = self.gap_bitmap(reorder_pkt);

    let span = self.highest_end.wrapping_sub(self.una);
    let elig_end = span.saturating_sub(reorder_pkt);
    let mut nack_cursor = 64u32;
    let mut cur_start: Option<u32> = None;
    let mut cur_end_r: u32 = 0;
    let mut seen_ooo = 0u32;

    let mut emit_range = |start_r: u32, end_r: u32| {
      if end_r <= start_r {
        return;
      }
      // Record NACK gaps beyond the 64-bit `gap_bitmap` horizon and before `highest_end - reorder_pkt`.
      if usize::from(ack.nack_cnt) < hole_max && nack_cursor < start_r && nack_cursor < elig_end {
        let gap_end = start_r.min(elig_end);
        while nack_cursor < gap_end && usize::from(ack.nack_cnt) < hole_max {
          ack.push_nack(self.una.wrapping_add(nack_cursor));
          nack_cursor += 1;
        }
      }
      if end_r > nack_cursor {
        nack_cursor = end_r;
      }

      let start_seq = self.una.wrapping_add(start_r);
      let len = u16::try_from(end_r - start_r).unwrap_or(u16::MAX);
      if ack.sack_li.len() < SACK_MAX {
        ack.push_sack(start_seq, len);
      } else if let Some(last) = ack.sack_li.last_mut() {
        // Always keep the newest tail range when SACK_MAX overflows.
        *last = SackRange {
          start: start_seq,
          len,
        };
      }
    };

    for k in 0..WORDS {
      if seen_ooo >= self.ooo_cnt {
        break;
      }
      let mut w = self.aligned_word(k);
      if w == 0 {
        if let Some(s) = cur_start.take() {
          emit_range(s, cur_end_r);
        }
        continue;
      }
      seen_ooo += w.count_ones();
      let base_rel = (k as u32) * 64;
      let mut bit = 0u32;
      while w != 0 {
        let tz = w.trailing_zeros();
        if tz > 0 {
          if let Some(s) = cur_start.take() {
            emit_range(s, cur_end_r);
          }
          w >>= tz;
          bit += tz;
        }
        let to = w.trailing_ones();
        let run_s = base_rel + bit;
        let run_e = run_s + to;
        match cur_start {
          Some(_) if cur_end_r == run_s => cur_end_r = run_e,
          Some(s) => {
            emit_range(s, cur_end_r);
            cur_start = Some(run_s);
            cur_end_r = run_e;
          }
          None => {
            cur_start = Some(run_s);
            cur_end_r = run_e;
          }
        }
        if to >= 64 - bit {
          break;
        }
        w >>= to;
        bit += to;
      }
    }

    for &(os, oe) in &self.overflow {
      let s_r = os.wrapping_sub(self.una);
      let e_r = s_r.saturating_add(oe.wrapping_sub(os));
      match cur_start {
        Some(_) if cur_end_r == s_r => cur_end_r = e_r,
        Some(s) => {
          emit_range(s, cur_end_r);
          cur_start = Some(s_r);
          cur_end_r = e_r;
        }
        None => {
          cur_start = Some(s_r);
          cur_end_r = e_r;
        }
      }
    }
    if let Some(s) = cur_start.take() {
      emit_range(s, cur_end_r);
    }
  }
}
