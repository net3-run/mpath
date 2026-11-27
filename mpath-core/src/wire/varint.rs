//! QUIC 2-bit prefix variable-length integer codec (RFC 9000 Section 16).

use mpath_codec::{Reader, Writer, varint::decode_quic};

use crate::error::{Error, Result};

/// Maximum representable 62-bit QUIC VarInt value.
pub const VARINT_MAX: u64 = (1u64 << 62) - 1;

/// Return the encoded byte length of `v` (1, 2, 4, or 8 bytes).
#[must_use]
#[inline]
pub const fn varint_len(v: u64) -> usize {
  if v < (1 << 6) {
    1
  } else if v < (1 << 14) {
    2
  } else if v < (1 << 30) {
    4
  } else {
    8
  }
}

/// Encode `v` into `w` using RFC 9000 2-bit VarInt framing.
#[inline]
pub fn encode_varint(w: &mut Writer<'_>, v: u64) -> Result<()> {
  if v < (1 << 6) {
    w.u8(v as u8)?;
  } else if v < (1 << 14) {
    w.u16_be((0x4000 | v) as u16)?;
  } else if v < (1 << 30) {
    w.u32_be(0x8000_0000 | (v as u32))?;
  } else if v <= VARINT_MAX {
    w.u64_be(0xC000_0000_0000_0000 | v)?;
  } else {
    return Err(Error::Frame);
  }
  Ok(())
}

/// Decode an RFC 9000 2-bit VarInt from `r`.
#[inline]
pub fn decode_varint(r: &mut Reader<'_>) -> Result<u64> {
  let (value, len) = decode_quic(r.rest())?;
  r.skip(len)?;
  Ok(value)
}
