use std::{mem::MaybeUninit, slice};

use crate::{Error, Result};

/// Maximum encoded byte width of a 64-bit unsigned varint.
pub const MAX_LEN: usize = 10;
/// Maximum representable RFC 9000 QUIC VarInt value.
pub const QUIC_MAX: u64 = (1u64 << 62) - 1;

/// Encoded byte count of an RFC 9000 QUIC VarInt (1, 2, 4 or 8).
#[must_use]
#[inline]
pub const fn quic_len(value: u64) -> usize {
  if value < (1 << 6) {
    1
  } else if value < (1 << 14) {
    2
  } else if value < (1 << 30) {
    4
  } else {
    8
  }
}

/// Writes an RFC 9000 QUIC VarInt (2-bit length prefix) into `out`.
#[inline]
pub fn encode_quic(value: u64, out: &mut [u8]) -> Result<usize> {
  if value > QUIC_MAX {
    return Err(Error::VarintOverflow);
  }
  let len = quic_len(value);
  let dst = out.get_mut(..len).ok_or(Error::BufferFull)?;
  match len {
    1 => dst[0] = value as u8,
    2 => dst.copy_from_slice(&((value as u16) | 0x4000).to_be_bytes()),
    4 => dst.copy_from_slice(&((value as u32) | 0x8000_0000).to_be_bytes()),
    _ => dst.copy_from_slice(&(value | 0xC000_0000_0000_0000).to_be_bytes()),
  }
  Ok(len)
}

/// Decodes an RFC 9000 QUIC VarInt in one predicted 8-byte load when possible.
///
/// The caller usually has at least eight bytes of a frame available; the fast
/// path then masks the low `len` bytes out of a single big-endian word, so the
/// 1/2/4/8-byte cases share one branch-free tail.
#[inline]
pub fn decode_quic(input: &[u8]) -> Result<(u64, usize)> {
  let first = *input.first().ok_or(Error::Truncated)?;
  let len = 1usize << (first >> 6);
  if let Some(&chunk) = input.first_chunk::<8>() {
    let word = u64::from_be_bytes(chunk);
    // The varint occupies the high `len` bytes, so shift them down first and
    // then strip the 2-bit length tag.
    let shift = 64 - len * 8;
    let mask = u64::MAX >> (66 - len * 8);
    return Ok(((word >> shift) & mask, len));
  }
  let slot = input.get(..len).ok_or(Error::Truncated)?;
  let mut value = u64::from(first & 0x3F);
  if let Some((_, tail)) = slot.split_first() {
    for &byte in tail {
      value = (value << 8) | u64::from(byte);
    }
  }
  Ok((value, len))
}

/// Encoded byte count of a minimal unsigned LEB128 varint.
#[must_use]
#[inline]
pub const fn encoded_len(value: u64) -> usize {
  let bit_len = (u64::BITS - (value | 1).leading_zeros()) as usize;
  bit_len.div_ceil(7)
}

/// Writes `need == encoded_len(value)` LEB128 bytes into `out` without bounds checks.
///
/// # Safety
/// Caller must guarantee `out.len() >= need` and `need == encoded_len(value)`.
#[inline]
pub(crate) unsafe fn write_uninit_exact(
  value: u64,
  out: &mut [MaybeUninit<u8>],
  need: usize,
) -> usize {
  let mut rest = value;
  let mut pos = 0;
  while rest >= 0x80 {
    // SAFETY: `pos < need - 1 < out.len()` by `encoded_len(value) == need`.
    unsafe { out.get_unchecked_mut(pos) }.write((rest as u8) | 0x80);
    rest >>= 7;
    pos += 1;
  }
  // SAFETY: `pos == need - 1 < out.len()`.
  unsafe { out.get_unchecked_mut(pos) }.write(rest as u8);
  need
}

/// Writes a canonical unsigned LEB128 varint into `out` and returns bytes written.
#[inline]
pub fn encode(value: u64, out: &mut [u8]) -> Result<usize> {
  let len = out.len();
  // SAFETY: `[u8]` and `[MaybeUninit<u8>]` have identical layout, and `encode_uninit`
  // only writes initialized bytes into `out`.
  let uninit =
    unsafe { slice::from_raw_parts_mut(out.as_mut_ptr().cast::<MaybeUninit<u8>>(), len) };
  encode_uninit(value, uninit)
}

/// Writes a canonical unsigned LEB128 varint into uninitialized memory without zeroing first.
#[inline]
pub fn encode_uninit(value: u64, out: &mut [MaybeUninit<u8>]) -> Result<usize> {
  let need = encoded_len(value);
  if out.len() < need {
    return Err(Error::BufferFull);
  }
  // SAFETY: `out.len() >= need` was just verified.
  Ok(unsafe { write_uninit_exact(value, out, need) })
}

/// Decodes a canonical unsigned LEB128 varint and returns `(value, length)`.
#[inline]
pub fn decode(input: &[u8]) -> Result<(u64, usize)> {
  let (&first, rest) = input.split_first().ok_or(Error::Truncated)?;
  if first < 0x80 {
    return Ok((u64::from(first), 1));
  }
  let mut value = u64::from(first & 0x7f);
  let mut shift = 7u32;
  for (offset, &byte) in rest.iter().take(MAX_LEN - 1).enumerate() {
    let low = u64::from(byte & 0x7f);
    if shift == 63 {
      if byte & 0x80 != 0 || low > 1 {
        return Err(Error::VarintOverflow);
      }
      if low == 0 {
        return Err(Error::VarintNotMinimal);
      }
      return Ok((value | (low << 63), MAX_LEN));
    }
    value |= low << shift;
    if byte & 0x80 == 0 {
      if low == 0 {
        return Err(Error::VarintNotMinimal);
      }
      return Ok((value, offset + 2));
    }
    shift += 7;
  }
  Err(Error::Truncated)
}
