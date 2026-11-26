use crate::{Error, Result, varint};

/// Cursor over a mutable output buffer with zero-copy reservation and backfill helpers.
pub struct Writer<'a> {
  buf: &'a mut [u8],
  pos: usize,
  overflow: bool,
}

impl<'a> Writer<'a> {
  #[must_use]
  #[inline]
  pub fn new(buf: &'a mut [u8]) -> Self {
    Self {
      buf,
      pos: 0,
      overflow: false,
    }
  }

  #[must_use]
  #[inline]
  pub const fn is_overflow(&self) -> bool {
    self.overflow
  }

  #[must_use]
  #[inline]
  pub const fn position(&self) -> usize {
    self.pos
  }

  /// Rewinds the cursor back to a prior position (e.g. rolling back an optional
  /// frame that did not fit) and clears any transient overflow flag.
  #[inline]
  pub const fn rewind(&mut self, pos: usize) {
    if pos <= self.pos {
      self.pos = pos;
      self.overflow = false;
    }
  }

  #[must_use]
  #[inline]
  pub const fn remaining(&self) -> usize {
    self.buf.len() - self.pos
  }

  #[must_use]
  #[inline]
  pub fn as_slice(&self) -> &[u8] {
    &self.buf[..self.pos]
  }

  #[must_use]
  #[inline]
  pub fn finish(self) -> &'a mut [u8] {
    &mut self.buf[..self.pos]
  }

  #[inline]
  fn take(&mut self, n: usize) -> Result<&mut [u8]> {
    let start = self.pos;
    let Some(end) = start.checked_add(n) else {
      self.overflow = true;
      return Err(Error::BufferFull);
    };
    let Some(slot) = self.buf.get_mut(start..end) else {
      self.overflow = true;
      return Err(Error::BufferFull);
    };
    self.pos = end;
    Ok(slot)
  }

  #[inline]
  pub fn reserve(&mut self, n: usize) -> Result<usize> {
    let start = self.pos;
    self.take(n)?.fill(0);
    Ok(start)
  }

  #[inline]
  pub fn u8(&mut self, value: u8) -> Result<()> {
    self.take(1)?[0] = value;
    Ok(())
  }

  #[inline]
  pub fn bool(&mut self, value: bool) -> Result<()> {
    self.u8(u8::from(value))
  }

  #[inline]
  pub fn u16_be(&mut self, value: u16) -> Result<()> {
    self.buf(&value.to_be_bytes())
  }

  #[inline]
  pub fn i16_be(&mut self, value: i16) -> Result<()> {
    self.u16_be(value as u16)
  }

  #[inline]
  pub fn u32_be(&mut self, value: u32) -> Result<()> {
    self.buf(&value.to_be_bytes())
  }

  #[inline]
  pub fn i32_be(&mut self, value: i32) -> Result<()> {
    self.u32_be(value as u32)
  }

  #[inline]
  pub fn u64_be(&mut self, value: u64) -> Result<()> {
    self.buf(&value.to_be_bytes())
  }

  #[inline]
  pub fn i64_be(&mut self, value: i64) -> Result<()> {
    self.u64_be(value as u64)
  }

  #[inline]
  pub fn u128_be(&mut self, value: u128) -> Result<()> {
    self.buf(&value.to_be_bytes())
  }

  #[inline]
  pub fn varint(&mut self, value: u64) -> Result<()> {
    let need = varint::encoded_len(value);
    let slot = self.take(need)?;
    varint::encode(value, slot)?;
    Ok(())
  }

  #[inline]
  pub fn buf(&mut self, value: &[u8]) -> Result<()> {
    self.take(value.len())?.copy_from_slice(value);
    Ok(())
  }

  #[must_use]
  #[inline]
  pub fn remaining_mut(&mut self) -> &mut [u8] {
    &mut self.buf[self.pos..]
  }

  #[inline]
  pub fn advance(&mut self, n: usize) -> Result<()> {
    self.take(n).map(|_| ())
  }

  #[inline]
  pub fn fill_u16_be(&mut self, at: usize, value: u16) -> Result<()> {
    let end = at.checked_add(2).ok_or(Error::BufferFull)?;
    let slot = self.buf.get_mut(at..end).ok_or(Error::BufferFull)?;
    slot.copy_from_slice(&value.to_be_bytes());
    Ok(())
  }

  #[inline]
  pub fn fill_u32_be(&mut self, at: usize, value: u32) -> Result<()> {
    let end = at.checked_add(4).ok_or(Error::BufferFull)?;
    let slot = self.buf.get_mut(at..end).ok_or(Error::BufferFull)?;
    slot.copy_from_slice(&value.to_be_bytes());
    Ok(())
  }
}
