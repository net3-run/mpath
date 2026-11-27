use std::mem::MaybeUninit;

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
  if out.len() < len {
    return Err(Error::BufferFull);
  }
  let tag = match len {
    1 => 0u64,
    2 => 0x4000,
    4 => 0x8000_0000,
    _ => 0xC000_0000_0000_0000,
  };
  let word = value | tag;
  out[..len].copy_from_slice(&word.to_be_bytes()[8 - len..]);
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
  if input.len() >= 8 {
    let word = u64::from_be_bytes(input[..8].try_into().map_err(|_| Error::Truncated)?);
    // The varint occupies the high `len` bytes, so shift them down first and
    // then strip the 2-bit length tag.
    let shift = 64 - len * 8;
    let mask = u64::MAX >> (66 - len * 8);
    return Ok(((word >> shift) & mask, len));
  }
  if input.len() < len {
    return Err(Error::Truncated);
  }
  let mut value = u64::from(first & 0x3F);
  for &byte in &input[1..len] {
    value = (value << 8) | u64::from(byte);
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
