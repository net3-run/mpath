//! Systematic decoder with a bounded symbol cache and active group slots.

use std::{array, collections::VecDeque};

use bytes::Bytes;

use super::{
  frame::{FEC_MAX_DATA, FEC_MAX_PARITY, FecParityFrame, SYM_LEN_HDR, decode_recovered_sym},
  gf::{GF_EXP, gf_inv, gf_mul_xor_slice, gf_scale_in_place},
};

/// Number of recent RX data symbols cached per path for parity matching.
const RX_SYM_CACHE_CAP: usize = 64;
/// Number of active RX FEC groups tracked per path.
const RX_GROUP_CAP: usize = 4;

#[derive(Clone, Debug)]
struct RxSymEntry {
  seq: u32,
  sym: Vec<u8>,
}

#[derive(Clone, Debug)]
struct RxFecGroup {
  active: bool,
  completed: bool,
  group_id: u32,
  data_cnt: u8,
  sym_len: usize,
  seq_li: [u32; FEC_MAX_DATA],
  have_data_mask: u16,
  have_p0: bool,
  have_p1: bool,
  p0: Vec<u8>,
  p1: Vec<u8>,
  rec_a: Vec<u8>,
  rec_b: Vec<u8>,
}

impl RxFecGroup {
  fn new() -> Self {
    Self {
      active: false,
      completed: false,
      group_id: 0,
      data_cnt: 0,
      sym_len: 0,
      seq_li: [0; FEC_MAX_DATA],
      have_data_mask: 0,
      have_p0: false,
      have_p1: false,
      p0: Vec::new(),
      p1: Vec::new(),
      rec_a: Vec::new(),
      rec_b: Vec::new(),
    }
  }

  fn reset_for(&mut self, frame: &FecParityFrame) {
    self.active = true;
    self.completed = false;
    self.group_id = frame.group_id;
    self.data_cnt = frame.data_cnt;
    self.sym_len = frame.coded.len();
    self.seq_li = frame.seq_li;
    self.have_data_mask = 0;
    self.have_p0 = false;
    self.have_p1 = false;
    self.p0.clear();
    self.p1.clear();
  }

  #[inline]
  const fn full_mask(&self) -> u16 {
    ((1u32 << self.data_cnt) - 1) as u16
  }

  fn absorb_sym(&mut self, idx: usize, sym: &[u8]) {
    let bit = 1u16 << idx;
    if (self.have_data_mask & bit) != 0 {
      return;
    }
    let len = sym.len().min(self.sym_len);
    if self.have_p0 && len > 0 {
      gf_mul_xor_slice(1, &sym[..len], &mut self.p0[..len]);
    }
    if self.have_p1 && len > 0 {
      gf_mul_xor_slice(GF_EXP[idx], &sym[..len], &mut self.p1[..len]);
    }
    self.have_data_mask |= bit;
  }

  fn try_recover(&mut self, out: &mut Vec<(u32, Bytes)>) {
    if self.completed {
      return;
    }
    let full = self.full_mask();
    let missing_mask = full & !self.have_data_mask;
    let missing_cnt = missing_mask.count_ones();
    if missing_cnt == 0 {
      self.completed = true;
      return;
    }
    let parity_cnt = u32::from(self.have_p0) + u32::from(self.have_p1);
    if missing_cnt > parity_cnt {
      return;
    }

    let sym_len = self.sym_len;
    if missing_cnt == 1 {
      let idx = missing_mask.trailing_zeros() as usize;
      self.rec_a.resize(sym_len, 0);
      if self.have_p0 {
        self.rec_a[..sym_len].copy_from_slice(&self.p0[..sym_len]);
      } else {
        self.rec_a[..sym_len].copy_from_slice(&self.p1[..sym_len]);
        gf_scale_in_place(gf_inv(GF_EXP[idx]), &mut self.rec_a[..sym_len]);
      }
      if let Some(frame_slice) = decode_recovered_sym(&self.rec_a[..sym_len]) {
        out.push((self.seq_li[idx], Bytes::copy_from_slice(frame_slice)));
      }
      self.have_data_mask |= 1u16 << idx;
      self.completed = true;
      return;
    }

    // Two lost data symbols {a, b} recovered via both P0 and P1.
    debug_assert!(self.have_p0 && self.have_p1 && missing_cnt == 2);
    let idx_a = missing_mask.trailing_zeros() as usize;
    let rest = missing_mask & !(1u16 << idx_a);
    let idx_b = rest.trailing_zeros() as usize;

    let ca = GF_EXP[idx_a];
    let cb = GF_EXP[idx_b];
    let inv_cab = gf_inv(ca ^ cb);

    // rec_b = (ca ^ cb)^(-1) * (ca * p0_rem ^ p1_rem)
    self.rec_b.resize(sym_len, 0);
    self.rec_b[..sym_len].copy_from_slice(&self.p1[..sym_len]);
    gf_mul_xor_slice(ca, &self.p0[..sym_len], &mut self.rec_b[..sym_len]);
    gf_scale_in_place(inv_cab, &mut self.rec_b[..sym_len]);

    // rec_a = p0_rem ^ rec_b
    self.rec_a.resize(sym_len, 0);
    self.rec_a[..sym_len].copy_from_slice(&self.p0[..sym_len]);
    gf_mul_xor_slice(1, &self.rec_b[..sym_len], &mut self.rec_a[..sym_len]);

    if let Some(frame_slice) = decode_recovered_sym(&self.rec_a[..sym_len]) {
      out.push((self.seq_li[idx_a], Bytes::copy_from_slice(frame_slice)));
    }
    if let Some(frame_slice) = decode_recovered_sym(&self.rec_b[..sym_len]) {
      out.push((self.seq_li[idx_b], Bytes::copy_from_slice(frame_slice)));
    }
    self.have_data_mask = full;
    self.completed = true;
  }
}

/// Per-path systematic RS(K, R <= 2) decoder with bounded pre-allocated history.
#[derive(Clone, Debug)]
pub struct FecDecoder {
  sym_cache: VecDeque<RxSymEntry>,
  group_li: [RxFecGroup; RX_GROUP_CAP],
  cursor: usize,
}

impl FecDecoder {
  #[must_use]
  pub fn new() -> Self {
    Self {
      sym_cache: VecDeque::with_capacity(RX_SYM_CACHE_CAP),
      group_li: array::from_fn(|_| RxFecGroup::new()),
      cursor: 0,
    }
  }

  /// Record a received Data packet (`seq`, post-header wire `frame_bytes`).
  ///
  /// Absorbs the symbol into any active FEC group and appends newly recovered
  /// `(pkt_seq, frame_bytes)` pairs to `out`.
  pub fn on_data_pkt(&mut self, seq: u32, frame_bytes: &[u8], out: &mut Vec<(u32, Bytes)>) {
    let sym_len = SYM_LEN_HDR + frame_bytes.len();
    if sym_len > u16::MAX as usize {
      return;
    }
    let mut entry = if self.sym_cache.len() >= RX_SYM_CACHE_CAP {
      self.sym_cache.pop_front().unwrap_or(RxSymEntry {
        seq,
        sym: Vec::new(),
      })
    } else {
      RxSymEntry {
        seq,
        sym: Vec::new(),
      }
    };
    entry.seq = seq;
    entry.sym.clear();
    entry.sym.reserve(sym_len);
    entry
      .sym
      .extend_from_slice(&(frame_bytes.len() as u16).to_be_bytes());
    entry.sym.extend_from_slice(frame_bytes);

    for grp in &mut self.group_li {
      if !grp.active || grp.completed {
        continue;
      }
      let cnt = usize::from(grp.data_cnt);
      for idx in 0..cnt {
        if grp.seq_li[idx] == seq {
          grp.absorb_sym(idx, &entry.sym);
          grp.try_recover(out);
          break;
        }
      }
    }
    self.sym_cache.push_back(entry);
  }

  /// Process an arriving parity packet and emit any recovered Data payloads into `out`.
  pub fn on_parity(&mut self, frame: &FecParityFrame, out: &mut Vec<(u32, Bytes)>) {
    let cnt = usize::from(frame.data_cnt);
    if cnt == 0 || cnt > FEC_MAX_DATA || usize::from(frame.parity_idx) >= FEC_MAX_PARITY {
      return;
    }
    let sym_len = frame.coded.len();
    if sym_len < SYM_LEN_HDR {
      return;
    }

    let slot = if let Some(idx) = self
      .group_li
      .iter()
      .position(|g| g.active && g.group_id == frame.group_id && g.data_cnt == frame.data_cnt)
    {
      idx
    } else if let Some(idx) = self.group_li.iter().position(|g| !g.active || g.completed) {
      self.group_li[idx].reset_for(frame);
      idx
    } else {
      let idx = self.cursor;
      self.cursor = (self.cursor + 1) % RX_GROUP_CAP;
      self.group_li[idx].reset_for(frame);
      idx
    };

    let sym_cache = &self.sym_cache;
    let grp = &mut self.group_li[slot];
    if grp.completed || grp.sym_len != sym_len {
      return;
    }

    let is_p0 = frame.parity_idx == 0;
    if (is_p0 && grp.have_p0) || (!is_p0 && (frame.parity_idx != 1 || grp.have_p1)) {
      return;
    }
    // Verify every already-arrived data symbol in this group is still cached;
    // otherwise an evicted symbol cannot be XORed out of the arriving parity.
    let mut cached_li: [Option<&[u8]>; FEC_MAX_DATA] = [None; FEC_MAX_DATA];
    for idx in 0..cnt {
      let bit = 1u16 << idx;
      if (grp.have_data_mask & bit) != 0 {
        let Some(cached) = sym_cache.iter().find(|e| e.seq == grp.seq_li[idx]) else {
          return;
        };
        cached_li[idx] = Some(cached.sym.as_slice());
      }
    }
    let parity = if is_p0 {
      grp.have_p0 = true;
      &mut grp.p0
    } else {
      grp.have_p1 = true;
      &mut grp.p1
    };
    parity.clear();
    parity.extend_from_slice(&frame.coded);
    for (idx, cached_opt) in cached_li.iter().enumerate().take(cnt) {
      if let Some(cached) = cached_opt {
        let coeff = if is_p0 { 1 } else { GF_EXP[idx] };
        let len = cached.len().min(sym_len);
        gf_mul_xor_slice(coeff, &cached[..len], &mut parity[..len]);
      }
    }

    // Absorb any cached symbols not yet accounted for in this group.
    for idx in 0..cnt {
      let bit = 1u16 << idx;
      if (grp.have_data_mask & bit) == 0
        && let Some(cached) = sym_cache.iter().find(|e| e.seq == grp.seq_li[idx])
      {
        grp.absorb_sym(idx, &cached.sym);
      }
    }

    grp.try_recover(out);
  }
}

impl Default for FecDecoder {
  fn default() -> Self {
    Self::new()
  }
}
