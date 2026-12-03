use fearless_simd::{Simd, SimdBase, u8x16, u8x32};

use crate::grid::Cursor;

/// The rendition bits an SGR sequence can change, packed for cheap comparison.
pub(super) type SgrState = (u32, u32, u32, u16);

#[inline]
pub(super) fn sgr_state(cursor: &Cursor) -> SgrState {
  (cursor.fg, cursor.bg, cursor.ul, cursor.attr)
}

#[inline]
pub(super) fn set_sgr_state(cursor: &mut Cursor, (fg, bg, ul, attr): SgrState) {
  cursor.fg = fg;
  cursor.bg = bg;
  cursor.ul = ul;
  cursor.attr = attr;
}

#[inline]
fn find_non_printable_ascii_simd<S: Simd>(simd: S, data: &[u8]) -> usize {
  let lo = u8x32::splat(simd, 0x20);
  let hi = u8x32::splat(simd, 0x5F);
  let mut i = 0usize;
  while i + 32 <= data.len() {
    let v = u8x32::from_slice(simd, &data[i..i + 32]);
    let diff = simd.sub_u8x32(v, lo);
    let mask = simd.simd_ge_u8x32(diff, hi);
    let bits = simd.to_bitmask_mask8x32(mask) as u32;
    if bits != 0 {
      return i + bits.trailing_zeros() as usize;
    }
    i += 32;
  }
  while i < data.len() && data[i] >= 0x20 && data[i] < 0x7F {
    i += 1;
  }
  i
}

#[inline]
fn find_non_printable_ascii_simd16<S: Simd>(simd: S, data: &[u8]) -> usize {
  let lo = u8x16::splat(simd, 0x20);
  let hi = u8x16::splat(simd, 0x5F);
  let mut i = 0usize;
  while i + 16 <= data.len() {
    let v = u8x16::from_slice(simd, &data[i..i + 16]);
    let diff = simd.sub_u8x16(v, lo);
    let mask = simd.simd_ge_u8x16(diff, hi);
    let bits = simd.to_bitmask_mask8x16(mask) as u32;
    if bits != 0 {
      return i + bits.trailing_zeros() as usize;
    }
    i += 16;
  }
  while i < data.len() && data[i] >= 0x20 && data[i] < 0x7F {
    i += 1;
  }
  i
}

#[inline]
pub(super) fn find_non_printable_ascii<S: Simd>(simd: S, data: &[u8]) -> usize {
  if data.len() < 16 {
    let mut i = 0usize;
    while i < data.len() && data[i] >= 0x20 && data[i] < 0x7F {
      i += 1;
    }
    return i;
  }
  if data.len() < 32 {
    return find_non_printable_ascii_simd16(simd, data);
  }
  find_non_printable_ascii_simd(simd, data)
}
