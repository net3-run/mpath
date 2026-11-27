use std::mem::MaybeUninit;

use crate::{Error, Result};

/// Maximum encoded byte width of a 64-bit unsigned varint.
pub const MAX_LEN: usize = 10;

/// Encoded byte count of a minimal unsigned LEB128 varint.
#[must_use]
#[inline]
pub const fn encoded_len(value: u64) -> usize {
  let bit_len = (u64::BITS - (value | 1).leading_zeros()) as usize;
  bit_len.div_ceil(7)
}

/// Writes a canonical unsigned LEB128 varint into `out` and returns bytes written.
#[inline]
pub fn encode(value: u64, out: &mut [u8]) -> Result<usize> {
  let need = encoded_len(value);
  if out.len() < need {
    return Err(Error::BufferFull);
  }
  let mut rest = value;
  let mut pos = 0;
  while rest >= 0x80 {
    out[pos] = (rest as u8) | 0x80;
    rest >>= 7;
    pos += 1;
  }
  out[pos] = rest as u8;
  Ok(pos + 1)
}

/// Writes a canonical unsigned LEB128 varint into uninitialized memory without zeroing first.
#[inline]
pub fn encode_uninit(value: u64, out: &mut [MaybeUninit<u8>]) -> Result<usize> {
  let need = encoded_len(value);
  if out.len() < need {
    return Err(Error::BufferFull);
  }
  let mut rest = value;
  let mut pos = 0;
  while rest >= 0x80 {
    out[pos].write((rest as u8) | 0x80);
    rest >>= 7;
    pos += 1;
  }
  out[pos].write(rest as u8);
  Ok(pos + 1)
}

/// Decodes a canonical unsigned LEB128 varint and returns `(value, length)`.
#[inline]
pub fn decode(input: &[u8]) -> Result<(u64, usize)> {
  let mut value = 0u64;
  for (idx, &byte) in input.iter().take(MAX_LEN).enumerate() {
    let low = u64::from(byte & 0x7f);
    if idx == MAX_LEN - 1 {
      if byte & 0x80 != 0 || low > 1 {
        return Err(Error::VarintOverflow);
      }
      if low == 0 {
        return Err(Error::VarintNotMinimal);
      }
      return Ok((value | (low << 63), MAX_LEN));
    }
    value |= low << (idx * 7);
    if byte & 0x80 == 0 {
      if idx > 0 && low == 0 {
        return Err(Error::VarintNotMinimal);
      }
      return Ok((value, idx + 1));
    }
  }
  Err(Error::Truncated)
}
