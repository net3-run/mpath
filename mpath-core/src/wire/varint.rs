//! QUIC 2-bit prefix variable-length integer codec (RFC 9000 Section 16).

use mpath_codec::{Reader, Writer};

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
  let first = r.u8()?;
  let prefix = first >> 6;
  let head = u64::from(first & 0x3F);
  match prefix {
    0 => Ok(head),
    1 => {
      let b1 = u64::from(r.u8()?);
      Ok((head << 8) | b1)
    }
    2 => {
      let buf = r.array::<3>()?;
      Ok((head << 24) | (u64::from(buf[0]) << 16) | (u64::from(buf[1]) << 8) | u64::from(buf[2]))
    }
    _ => {
      let buf = r.array::<7>()?;
      Ok(
        (head << 56)
          | (u64::from(buf[0]) << 48)
          | (u64::from(buf[1]) << 40)
          | (u64::from(buf[2]) << 32)
          | (u64::from(buf[3]) << 24)
          | (u64::from(buf[4]) << 16)
          | (u64::from(buf[5]) << 8)
          | u64::from(buf[6]),
      )
    }
  }
}
