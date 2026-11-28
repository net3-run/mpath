//! Fixed-block systematic Reed-Solomon GF(256) forward error correction.
//!
//! Uses polynomial `0x11D` (`x^8 + x^4 + x^3 + x^2 + 1`, primitive element `2`)
//! with compile-time nibble split lookup tables vectorized via `fearless_simd`.
//! Strictly bounded systematic block coding (`1 <= K <= 16`, `0 <= R <= 2`):
//! parity 0 is pure XOR (`c_i = 1`), parity 1 uses distinct Vandermonde powers
//! `c_i = alpha^i`. Any 1 or 2 lost symbols in a block recover in closed form.

use std::{array, collections::VecDeque};

use bytes::Bytes;
use fearless_simd::{Level, Simd, SimdBase, dispatch, u8x32};
use mpath_codec::{Reader, Writer};

use crate::{
  error::{Error, Result},
  wire::varint::{decode_varint, encode_varint, varint_len},
};

/// Maximum data packets per fixed FEC block.
pub const FEC_MAX_DATA: usize = 16;
/// Maximum parity packets per fixed FEC block (`P0` and `P1`).
pub const FEC_MAX_PARITY: usize = 2;
/// Header overhead prepended inside each coded symbol (`orig_len: u16` BE).
const SYM_LEN_HDR: usize = 2;
/// Number of recent RX data symbols cached per path for parity matching.
const RX_SYM_CACHE_CAP: usize = 32;
/// Number of active RX FEC groups tracked per path.
const RX_GROUP_CAP: usize = 4;
/// Acked data packets per loss-estimation window.
const FEC_SAMPLE_ACK_PKT: u32 = 128;
/// Quiet acked packets before the density rung decays one step.
const FEC_DECAY_ACK_PKT: u32 = 1024;
/// Recovery demand is scaled up by `3/2` to cover bursty loss, where a single
/// declared hole often hides a multi-packet burst.
const FEC_DEMAND_NUM: u32 = 3;
const FEC_DEMAND_DEN: u32 = 2;
/// Hard cap on adaptive parity overhead. Up to 10% loss must stay within 25%;
/// beyond that parity stays bounded and the residual falls back to repair.
const FEC_MAX_OVERHEAD_PPM: u32 = 250_000;
/// Density ladder ordered by strictly increasing parity overhead `R / K`.
/// A target overhead picks the first rung at or above it, so density tracks
/// observed demand in 1/14 steps instead of jumping to a single dense step.
const FEC_LADDER: [(u8, u8); 13] = [
  (16, 1),
  (14, 1),
  (12, 1),
  (10, 1),
  (8, 1),
  (14, 2),
  (12, 2),
  (10, 2),
  (8, 2),
  (7, 2),
  (6, 2),
  (5, 2),
  (4, 2),
];

/// Parity overhead of a `(K, R)` pair in parts per million.
#[must_use]
#[inline]
const fn overhead_ppm(k: u8, r: u8) -> u32 {
  if k == 0 {
    return u32::MAX;
  }
  (r as u32 * 1_000_000) / k as u32
}

/// Primitive polynomial `0x11D` reduced without the `x^8` term (`0x1D`).
const GF_POLY: u8 = 0x1D;

const fn build_exp_log() -> ([u8; 512], [u8; 256]) {
  let mut exp = [0u8; 512];
  let mut log = [0u8; 256];
  let mut x: u16 = 1;
  let mut i = 0usize;
  while i < 255 {
    let b = x as u8;
    exp[i] = b;
    exp[i + 255] = b;
    log[b as usize] = i as u8;
    x <<= 1;
    if (x & 0x100) != 0 {
      x ^= (GF_POLY as u16) | 0x100;
    }
    i += 1;
  }
  exp[510] = exp[0];
  exp[511] = exp[1];
  (exp, log)
}

const EXP_LOG: ([u8; 512], [u8; 256]) = build_exp_log();
const GF_EXP: [u8; 512] = EXP_LOG.0;
const GF_LOG: [u8; 256] = EXP_LOG.1;

#[must_use]
#[inline]
pub const fn gf_mul(a: u8, b: u8) -> u8 {
  if a == 0 || b == 0 {
    0
  } else {
    GF_EXP[GF_LOG[a as usize] as usize + GF_LOG[b as usize] as usize]
  }
}

#[must_use]
#[inline]
pub const fn gf_inv(a: u8) -> u8 {
  debug_assert!(a != 0);
  GF_EXP[255 - GF_LOG[a as usize] as usize]
}

const fn build_mul_nibble_tables() -> ([[u8; 32]; 256], [[u8; 32]; 256]) {
  let mut lo = [[0u8; 32]; 256];
  let mut hi = [[0u8; 32]; 256];
  let mut c = 0usize;
  while c < 256 {
    let mut n = 0usize;
    while n < 16 {
      let vl = gf_mul(c as u8, n as u8);
      let vh = gf_mul(c as u8, (n << 4) as u8);
      lo[c][n] = vl;
      lo[c][n + 16] = vl;
      hi[c][n] = vh;
      hi[c][n + 16] = vh;
      n += 1;
    }
    c += 1;
  }
  (lo, hi)
}

const NIBBLE_TABLES: ([[u8; 32]; 256], [[u8; 32]; 256]) = build_mul_nibble_tables();
const GF_MUL_LO: [[u8; 32]; 256] = NIBBLE_TABLES.0;
const GF_MUL_HI: [[u8; 32]; 256] = NIBBLE_TABLES.1;

#[inline(always)]
fn simd_xor_accumulate<S: Simd>(simd: S, src: &[u8], dst: &mut [u8]) {
  let n = src.len();
  debug_assert!(dst.len() >= n);
  let mut off = 0usize;
  while off + 32 <= n {
    let s = u8x32::from_slice(simd, &src[off..off + 32]);
    let d = u8x32::from_slice(simd, &dst[off..off + 32]);
    let out = simd.xor_u8x32(d, s);
    out.store_slice(&mut dst[off..off + 32]);
    off += 32;
  }
  for (d, &s) in dst[off..n].iter_mut().zip(&src[off..]) {
    *d ^= s;
  }
}

#[inline(always)]
fn simd_gf_mul_xor<S: Simd>(simd: S, coeff: u8, src: &[u8], dst: &mut [u8]) {
  let n = src.len();
  debug_assert!(dst.len() >= n);
  let lo_tbl = u8x32::from_slice(simd, &GF_MUL_LO[coeff as usize]);
  let hi_tbl = u8x32::from_slice(simd, &GF_MUL_HI[coeff as usize]);
  let mask = u8x32::splat(simd, 0x0F);

  let mut off = 0usize;
  while off + 32 <= n {
    let v = u8x32::from_slice(simd, &src[off..off + 32]);
    let d = u8x32::from_slice(simd, &dst[off..off + 32]);
    let lo_idx = simd.and_u8x32(v, mask);
    let hi_idx = simd.and_u8x32(simd.shr_u8x32(v, 4), mask);
    let p_lo = simd.swizzle_dyn_within_blocks_u8x32(lo_tbl, lo_idx);
    let p_hi = simd.swizzle_dyn_within_blocks_u8x32(hi_tbl, hi_idx);
    let prod = simd.xor_u8x32(p_lo, p_hi);
    let out = simd.xor_u8x32(d, prod);
    out.store_slice(&mut dst[off..off + 32]);
    off += 32;
  }
  let lo_row = &GF_MUL_LO[coeff as usize];
  let hi_row = &GF_MUL_HI[coeff as usize];
  for (d, &b) in dst[off..n].iter_mut().zip(&src[off..]) {
    *d ^= lo_row[(b & 0x0F) as usize] ^ hi_row[(b >> 4) as usize];
  }
}

#[inline(always)]
fn simd_gf_scale_in_place<S: Simd>(simd: S, coeff: u8, buf: &mut [u8]) {
  let n = buf.len();
  let lo_tbl = u8x32::from_slice(simd, &GF_MUL_LO[coeff as usize]);
  let hi_tbl = u8x32::from_slice(simd, &GF_MUL_HI[coeff as usize]);
  let mask = u8x32::splat(simd, 0x0F);

  let mut off = 0usize;
  while off + 32 <= n {
    let v = u8x32::from_slice(simd, &buf[off..off + 32]);
    let lo_idx = simd.and_u8x32(v, mask);
    let hi_idx = simd.and_u8x32(simd.shr_u8x32(v, 4), mask);
    let p_lo = simd.swizzle_dyn_within_blocks_u8x32(lo_tbl, lo_idx);
    let p_hi = simd.swizzle_dyn_within_blocks_u8x32(hi_tbl, hi_idx);
    let out = simd.xor_u8x32(p_lo, p_hi);
    out.store_slice(&mut buf[off..off + 32]);
    off += 32;
  }
  let lo_row = &GF_MUL_LO[coeff as usize];
  let hi_row = &GF_MUL_HI[coeff as usize];
  for b in &mut buf[off..n] {
    *b = lo_row[(*b & 0x0F) as usize] ^ hi_row[(*b >> 4) as usize];
  }
}

/// Compute `dst[..src.len()] ^= coeff * src` in GF(256) using SIMD split-nibble multiply.
#[inline]
pub fn gf_mul_xor_slice(coeff: u8, src: &[u8], dst: &mut [u8]) {
  if coeff == 0 || src.is_empty() {
    return;
  }
  if coeff == 1 {
    dispatch!(Level::new(), simd => simd_xor_accumulate(simd, src, dst));
    return;
  }
  dispatch!(Level::new(), simd => simd_gf_mul_xor(simd, coeff, src, dst));
}

/// Scale `buf` in-place by `coeff` in GF(256) using SIMD split-nibble multiply.
#[inline]
pub fn gf_scale_in_place(coeff: u8, buf: &mut [u8]) {
  if coeff == 1 || buf.is_empty() {
    return;
  }
  if coeff == 0 {
    buf.fill(0);
    return;
  }
  dispatch!(Level::new(), simd => simd_gf_scale_in_place(simd, coeff, buf));
}

/// Parity packet emitted alongside a completed fixed-size data block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FecParityFrame {
  pub group_id: u32,
  pub parity_idx: u8,
  pub data_cnt: u8,
  pub seq_li: [u32; FEC_MAX_DATA],
  pub coded: Bytes,
}

impl FecParityFrame {
  /// Encoded wire size of this parity frame.
  #[must_use]
  pub fn encoded_len(&self) -> usize {
    let cnt = usize::from(self.data_cnt).min(FEC_MAX_DATA);
    let mut len = varint_len(u64::from(self.group_id)) + 2 + varint_len(self.coded.len() as u64);
    if cnt > 0 {
      len += varint_len(u64::from(self.seq_li[0]));
      for idx in 1..cnt {
        let delta = self.seq_li[idx].wrapping_sub(self.seq_li[idx - 1]);
        len += varint_len(u64::from(delta));
      }
    }
    len + self.coded.len()
  }

  /// Encode parity frame fields and coded payload into `w`.
  pub fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    let cnt = usize::from(self.data_cnt);
    if cnt == 0 || cnt > FEC_MAX_DATA || usize::from(self.parity_idx) >= FEC_MAX_PARITY {
      return Err(Error::Frame);
    }
    encode_varint(w, u64::from(self.group_id))?;
    w.u8(self.parity_idx)?;
    w.u8(self.data_cnt)?;
    encode_varint(w, u64::from(self.seq_li[0]))?;
    for idx in 1..cnt {
      let delta = self.seq_li[idx].wrapping_sub(self.seq_li[idx - 1]);
      encode_varint(w, u64::from(delta))?;
    }
    encode_varint(w, self.coded.len() as u64)?;
    w.buf(&self.coded)?;
    Ok(())
  }

  /// Decode parity frame fields and copy coded slice from `r`.
  pub fn decode(r: &mut Reader<'_>) -> Result<Self> {
    let group_id = u32::try_from(decode_varint(r)?).map_err(|_| Error::Frame)?;
    let parity_idx = r.u8()?;
    let data_cnt = r.u8()?;
    let cnt = usize::from(data_cnt);
    if cnt == 0 || cnt > FEC_MAX_DATA || usize::from(parity_idx) >= FEC_MAX_PARITY {
      return Err(Error::Frame);
    }
    let mut seq_li = [0u32; FEC_MAX_DATA];
    seq_li[0] = u32::try_from(decode_varint(r)?).map_err(|_| Error::Frame)?;
    for idx in 1..cnt {
      let delta = u32::try_from(decode_varint(r)?).map_err(|_| Error::Frame)?;
      seq_li[idx] = seq_li[idx - 1].wrapping_add(delta);
    }
    let coded_len = usize::try_from(decode_varint(r)?).map_err(|_| Error::Frame)?;
    if coded_len < SYM_LEN_HDR {
      return Err(Error::Frame);
    }
    let coded = Bytes::copy_from_slice(r.take(coded_len)?);
    Ok(Self {
      group_id,
      parity_idx,
      data_cnt,
      seq_li,
      coded,
    })
  }
}

#[inline]
fn write_sym_hdr(dst: &mut [u8], payload_len: usize) {
  let len_be = (payload_len as u16).to_be_bytes();
  dst[0] = len_be[0];
  dst[1] = len_be[1];
}

/// Extract the original frame slice from a recovered coded symbol buffer.
#[must_use]
#[inline]
pub fn decode_recovered_sym(sym: &[u8]) -> Option<&[u8]> {
  if sym.len() < SYM_LEN_HDR {
    return None;
  }
  let orig_len = usize::from(u16::from_be_bytes([sym[0], sym[1]]));
  let end = SYM_LEN_HDR.checked_add(orig_len)?;
  sym.get(SYM_LEN_HDR..end)
}

/// Per-path systematic RS(K, R <= 2) encoder accumulating fixed-size parity blocks.
#[derive(Clone, Debug)]
pub struct FecEncoder {
  group_len: u8,
  parity_cnt: u8,
  base_group_len: u8,
  base_parity_cnt: u8,
  /// Adaptive rungs above the configured `(K, R)`; `0` is the configured pair.
  rung: u8,
  last_recovered: u64,
  win_acked: u32,
  win_recovered: u32,
  win_lost: u32,
  quiet_acked: u32,
  next_group_id: u32,
  count: usize,
  max_sym_len: usize,
  seq_li: [u32; FEC_MAX_DATA],
  p0: Vec<u8>,
  p1: Vec<u8>,
  scratch: Vec<u8>,
}

impl FecEncoder {
  /// Create an encoder with block length `group_len` (`1..=16`) and `parity_cnt` (`0..=2`).
  #[must_use]
  pub fn new(group_len: u8, parity_cnt: u8) -> Self {
    let k = group_len.clamp(1, FEC_MAX_DATA as u8);
    let r = parity_cnt.min(FEC_MAX_PARITY as u8);
    Self {
      group_len: k,
      parity_cnt: r,
      base_group_len: k,
      base_parity_cnt: r,
      rung: 0,
      last_recovered: 0,
      win_acked: 0,
      win_recovered: 0,
      win_lost: 0,
      quiet_acked: 0,
      next_group_id: 0,
      count: 0,
      max_sym_len: 0,
      seq_li: [0; FEC_MAX_DATA],
      p0: Vec::new(),
      p1: Vec::new(),
      scratch: Vec::new(),
    }
  }

  /// Reconfigure block parameters without reallocating internal scratch buffers.
  pub fn configure(&mut self, group_len: u8, parity_cnt: u8) {
    let k = group_len.clamp(1, FEC_MAX_DATA as u8);
    let r = parity_cnt.min(FEC_MAX_PARITY as u8);
    self.base_group_len = k;
    self.base_parity_cnt = r;
    self.rung = 0;
    self.reset_window();
    if self.group_len != k || self.parity_cnt != r {
      self.group_len = k;
      self.parity_cnt = r;
      self.reset_block();
    }
  }

  /// Current data symbols per FEC block (adaptive).
  #[must_use]
  #[inline]
  pub const fn group_len(&self) -> u8 {
    self.group_len
  }

  /// Current parity symbols per FEC block (adaptive).
  #[must_use]
  #[inline]
  pub const fn parity_cnt(&self) -> u8 {
    self.parity_cnt
  }

  /// Configured parity symbols per block before adaptation.
  #[must_use]
  #[inline]
  pub const fn base_parity_cnt(&self) -> u8 {
    self.base_parity_cnt
  }

  /// Current adaptive rung (`0` = configured ratio, higher = denser).
  #[must_use]
  #[inline]
  pub const fn adapt_level(&self) -> u8 {
    self.rung
  }

  /// True when the current block ratio differs from the configured ratio.
  #[must_use]
  #[inline]
  pub const fn is_adapted(&self) -> bool {
    self.rung > 0
  }

  /// Feeds the peer's cumulative FEC-recovered packet counter into the parity
  /// ladder. Recovered holes and locally declared losses are accumulated over
  /// an acked-packet window, so the density target follows the measured loss
  /// rate instead of jumping to the densest step on the first recovery.
  pub fn on_ack_feedback(&mut self, recovered_cnt: u64, acked_pkt: u32) {
    if self.base_parity_cnt == 0 {
      return;
    }
    let delta = if recovered_cnt >= self.last_recovered {
      recovered_cnt - self.last_recovered
    } else {
      // Peer counter restarted; re-baseline without fabricating demand.
      self.last_recovered = recovered_cnt;
      return;
    };
    self.last_recovered = recovered_cnt;
    self.win_acked = self.win_acked.saturating_add(acked_pkt);
    self.win_recovered = self
      .win_recovered
      .saturating_add(u32::try_from(delta).unwrap_or(u32::MAX));
    self.sample_loss();
  }

  /// Records one data packet declared lost locally. Retransmitted holes that
  /// parity could not repair are part of the true loss rate, so counting them
  /// keeps the target from collapsing when bursts exceed the parity depth.
  pub fn on_loss_signal(&mut self) {
    if self.base_parity_cnt == 0 {
      return;
    }
    self.win_lost = self.win_lost.saturating_add(1);
  }

  /// Configured parity overhead in ppm; zero when FEC is disabled.
  fn base_ppm(&self) -> u32 {
    overhead_ppm(self.base_group_len, self.base_parity_cnt)
  }

  /// `(K, R)` for rung `n`: `0` is the configured pair, `n > 0` walks the
  /// density ladder in increasing overhead above the configured pair.
  fn rung_param(&self, rung: u8) -> (u8, u8) {
    if rung == 0 {
      return (self.base_group_len, self.base_parity_cnt);
    }
    let base_ppm = self.base_ppm();
    let mut n = 0u8;
    for &(k, r) in &FEC_LADDER {
      if overhead_ppm(k, r) > base_ppm {
        n += 1;
        if n == rung {
          return (k, r);
        }
      }
    }
    FEC_LADDER[FEC_LADDER.len() - 1]
  }

  /// Smallest rung whose overhead covers `ppm`, or the densest rung.
  fn rung_for_ppm(&self, ppm: u32) -> u8 {
    let base_ppm = self.base_ppm();
    if ppm <= base_ppm {
      return 0;
    }
    let mut best = 0u8;
    let mut n = 0u8;
    for &(k, r) in &FEC_LADDER {
      let step_ppm = overhead_ppm(k, r);
      if step_ppm <= base_ppm {
        continue;
      }
      n += 1;
      best = n;
      if step_ppm >= ppm {
        break;
      }
    }
    best
  }

  fn reset_window(&mut self) {
    self.win_acked = 0;
    self.win_recovered = 0;
    self.win_lost = 0;
  }

  /// Re-evaluates the loss estimate once a full acked-packet window closed.
  fn sample_loss(&mut self) {
    if self.win_acked < FEC_SAMPLE_ACK_PKT {
      return;
    }
    let hole = self.win_recovered.saturating_add(self.win_lost);
    let total = self.win_acked.saturating_add(hole);
    let loss_ppm = if total == 0 {
      0
    } else {
      u32::try_from(u64::from(hole) * 1_000_000 / u64::from(total)).unwrap_or(u32::MAX)
    };
    let needed = loss_ppm.saturating_mul(FEC_DEMAND_NUM) / FEC_DEMAND_DEN;
    let needed = needed.min(FEC_MAX_OVERHEAD_PPM);
    let want = self.rung_for_ppm(needed);
    if want > self.rung {
      // One rung per sample: a single bursty window must not slam the ladder
      // to its densest step, which would then take seconds of quiet to decay.
      self.rung += 1;
      self.quiet_acked = 0;
    } else if self.rung > 0 {
      self.quiet_acked = self.quiet_acked.saturating_add(self.win_acked);
      if self.quiet_acked >= FEC_DECAY_ACK_PKT {
        self.rung -= 1;
        self.quiet_acked = 0;
      }
    }
    self.reset_window();
  }

  /// `(K, R)` target for the current density rung.
  fn desired(&self) -> (u8, u8) {
    self.rung_param(self.rung)
  }

  /// Applies the ladder at a block boundary so no pending symbol is dropped.
  /// A no-op while a block is open; the sender calls this before coding each
  /// new block.
  pub fn apply_ratio(&mut self) {
    if self.count != 0 {
      return;
    }
    let (k, r) = self.desired();
    if k != self.group_len || r != self.parity_cnt {
      self.group_len = k;
      self.parity_cnt = r;
      self.reset_block();
    }
  }

  #[must_use]
  #[inline]
  pub const fn is_enabled(&self) -> bool {
    self.parity_cnt > 0
  }

  #[must_use]
  #[inline]
  pub const fn pending_cnt(&self) -> usize {
    self.count
  }

  /// Discard uncommitted partial block symbols.
  pub fn reset_block(&mut self) {
    self.count = 0;
    self.max_sym_len = 0;
  }

  /// Push one sent Data packet (`seq`, post-header wire `frame_bytes`).
  ///
  /// Returns `true` when the block reached `group_len` and is ready to flush.
  pub fn push_data(&mut self, seq: u32, frame_bytes: &[u8]) -> bool {
    if self.parity_cnt == 0 {
      return false;
    }
    let sym_len = SYM_LEN_HDR + frame_bytes.len();
    if sym_len > u16::MAX as usize {
      return false;
    }
    if self.count == 0 {
      self.p0.fill(0);
      if self.parity_cnt > 1 {
        self.p1.fill(0);
      }
      self.max_sym_len = 0;
    }
    if sym_len > self.p0.len() {
      self.p0.resize(sym_len, 0);
    }
    // `P1` may be allocated later than `P0` when the ladder raises parity, so
    // each accumulator tracks its own length.
    if self.parity_cnt > 1 && sym_len > self.p1.len() {
      self.p1.resize(sym_len, 0);
    }
    if self.scratch.len() < sym_len {
      self.scratch.resize(sym_len, 0);
    }
    self.max_sym_len = self.max_sym_len.max(sym_len);

    write_sym_hdr(&mut self.scratch[..sym_len], frame_bytes.len());
    self.scratch[SYM_LEN_HDR..sym_len].copy_from_slice(frame_bytes);

    let idx = self.count;
    self.seq_li[idx] = seq;
    gf_mul_xor_slice(1, &self.scratch[..sym_len], &mut self.p0[..sym_len]);
    if self.parity_cnt > 1 {
      let coeff = GF_EXP[idx];
      gf_mul_xor_slice(coeff, &self.scratch[..sym_len], &mut self.p1[..sym_len]);
    }
    self.count += 1;
    self.count >= usize::from(self.group_len)
  }

  /// Finalize the current block (full or partial flush) into `out`.
  pub fn flush(&mut self, out: &mut [Option<FecParityFrame>; FEC_MAX_PARITY]) -> usize {
    for slot in out.iter_mut() {
      *slot = None;
    }
    if self.parity_cnt == 0 || self.count == 0 {
      self.reset_block();
      return 0;
    }
    let group_id = self.next_group_id;
    self.next_group_id = self.next_group_id.wrapping_add(1);
    let data_cnt = self.count as u8;
    let sym_len = self.max_sym_len;
    let emitted = usize::from(self.parity_cnt);

    out[0] = Some(FecParityFrame {
      group_id,
      parity_idx: 0,
      data_cnt,
      seq_li: self.seq_li,
      coded: Bytes::copy_from_slice(&self.p0[..sym_len]),
    });
    if emitted > 1 {
      out[1] = Some(FecParityFrame {
        group_id,
        parity_idx: 1,
        data_cnt,
        seq_li: self.seq_li,
        coded: Bytes::copy_from_slice(&self.p1[..sym_len]),
      });
    }
    self.reset_block();
    emitted
  }
}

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
    entry.sym.resize(sym_len, 0);
    write_sym_hdr(&mut entry.sym[..sym_len], frame_bytes.len());
    entry.sym[SYM_LEN_HDR..sym_len].copy_from_slice(frame_bytes);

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

    let grp = &mut self.group_li[slot];
    if grp.completed || grp.sym_len != sym_len {
      return;
    }

    if frame.parity_idx == 0 && !grp.have_p0 {
      grp.p0.resize(sym_len, 0);
      grp.p0[..sym_len].copy_from_slice(&frame.coded);
      grp.have_p0 = true;
      for idx in 0..cnt {
        let bit = 1u16 << idx;
        if (grp.have_data_mask & bit) != 0
          && let Some(cached) = self.sym_cache.iter().find(|e| e.seq == grp.seq_li[idx])
        {
          let len = cached.sym.len().min(sym_len);
          gf_mul_xor_slice(1, &cached.sym[..len], &mut grp.p0[..len]);
        }
      }
    } else if frame.parity_idx == 1 && !grp.have_p1 {
      grp.p1.resize(sym_len, 0);
      grp.p1[..sym_len].copy_from_slice(&frame.coded);
      grp.have_p1 = true;
      for idx in 0..cnt {
        let bit = 1u16 << idx;
        if (grp.have_data_mask & bit) != 0
          && let Some(cached) = self.sym_cache.iter().find(|e| e.seq == grp.seq_li[idx])
        {
          let len = cached.sym.len().min(sym_len);
          gf_mul_xor_slice(GF_EXP[idx], &cached.sym[..len], &mut grp.p1[..len]);
        }
      }
    } else {
      return;
    }

    // Absorb any cached symbols not yet accounted for in this group.
    for idx in 0..cnt {
      let bit = 1u16 << idx;
      if (grp.have_data_mask & bit) == 0
        && let Some(cached) = self.sym_cache.iter().find(|e| e.seq == grp.seq_li[idx])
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
