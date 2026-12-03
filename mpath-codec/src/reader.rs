use crate::{Error, Result, varint};

/// Cursor over an immutable wire buffer. Decoded slices borrow zero-copy from input.
pub struct Reader<'a> {
  buf: &'a [u8],
  pos: usize,
}

impl<'a> Reader<'a> {
  #[must_use]
  #[inline]
  pub const fn new(buf: &'a [u8]) -> Self {
    Self { buf, pos: 0 }
  }

  #[must_use]
  #[inline]
  pub const fn position(&self) -> usize {
    self.pos
  }

  #[must_use]
  #[inline]
  pub const fn remaining(&self) -> usize {
    self.buf.len() - self.pos
  }

  #[must_use]
  #[inline]
  pub const fn is_empty(&self) -> bool {
    self.pos == self.buf.len()
  }

  #[must_use]
  #[inline]
  pub fn rest(&self) -> &'a [u8] {
    // SAFETY: `self.pos <= self.buf.len()` is maintained by all cursor advances.
    unsafe { self.buf.get_unchecked(self.pos..) }
  }

  #[inline]
  pub fn take(&mut self, n: usize) -> Result<&'a [u8]> {
    let start = self.pos;
    if n > self.buf.len() - start {
      return Err(Error::Truncated);
    }
    let end = start + n;
    // SAFETY: `start <= len` and `end <= len` were just proven.
    let slot = unsafe { self.buf.get_unchecked(start..end) };
    self.pos = end;
    Ok(slot)
  }

  #[inline]
  pub fn take_rest(&mut self) -> &'a [u8] {
    // SAFETY: `self.pos <= self.buf.len()` is maintained by all cursor advances.
    let slot = unsafe { self.buf.get_unchecked(self.pos..) };
    self.pos = self.buf.len();
    slot
  }

  #[inline]
  pub fn skip(&mut self, n: usize) -> Result<()> {
    self.take(n).map(|_| ())
  }

  #[inline]
  pub fn u8(&mut self) -> Result<u8> {
    let [byte] = self.array()?;
    Ok(byte)
  }

  #[inline]
  pub fn bool(&mut self) -> Result<bool> {
    match self.u8()? {
      0 => Ok(false),
      1 => Ok(true),
      _ => Err(Error::Bool),
    }
  }

  #[inline]
  pub fn u16_be(&mut self) -> Result<u16> {
    self.array().map(u16::from_be_bytes)
  }

  #[inline]
  pub fn i16_be(&mut self) -> Result<i16> {
    self.u16_be().map(|v| v as i16)
  }

  #[inline]
  pub fn u32_be(&mut self) -> Result<u32> {
    self.array().map(u32::from_be_bytes)
  }

  #[inline]
  pub fn i32_be(&mut self) -> Result<i32> {
    self.u32_be().map(|v| v as i32)
  }

  #[inline]
  pub fn u64_be(&mut self) -> Result<u64> {
    self.array().map(u64::from_be_bytes)
  }

  #[inline]
  pub fn i64_be(&mut self) -> Result<i64> {
    self.u64_be().map(|v| v as i64)
  }

  #[inline]
  pub fn u128_be(&mut self) -> Result<u128> {
    self.array().map(u128::from_be_bytes)
  }

  #[inline]
  pub fn varint(&mut self) -> Result<u64> {
    let (value, n) = varint::decode(self.rest())?;
    self.pos += n;
    Ok(value)
  }

  /// Decodes an RFC 9000 QUIC VarInt (2-bit length prefix) from the cursor.
  #[inline]
  pub fn quic_varint(&mut self) -> Result<u64> {
    let (value, n) = varint::decode_quic(self.rest())?;
    self.pos += n;
    Ok(value)
  }

  #[inline]
  pub fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
    let slot = self.take(N)?;
    // SAFETY: `take(N)` returns a slice of exact length `N`.
    Ok(unsafe { slot.as_ptr().cast::<[u8; N]>().read() })
  }
}
