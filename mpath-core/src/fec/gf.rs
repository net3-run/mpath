//! GF(256) arithmetic and SIMD split-nibble kernels for polynomial `0x11D`.

use fearless_simd::{Level, Simd, SimdBase, dispatch, u8x32};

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
pub(super) const GF_EXP: [u8; 512] = EXP_LOG.0;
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

/// One split-nibble GF(256) multiply lookup table.
type NibbleTable = [[u8; 32]; 256];
/// Low and high split-nibble multiply lookup tables.
type NibbleTablePair = (NibbleTable, NibbleTable);

const fn build_mul_nibble_table() -> NibbleTablePair {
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

const NIBBLE_TABLE_PAIR: NibbleTablePair = build_mul_nibble_table();
const GF_MUL_LO: [[u8; 32]; 256] = NIBBLE_TABLE_PAIR.0;
const GF_MUL_HI: [[u8; 32]; 256] = NIBBLE_TABLE_PAIR.1;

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
