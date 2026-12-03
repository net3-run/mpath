use std::{mem::MaybeUninit, ptr, slice};

use crate::{Error, Result, varint};

/// Cursor over a mutable output buffer with zero-copy reservation and backfill helpers.
pub struct Writer<'a> {
  buf: &'a mut [MaybeUninit<u8>],
  pos: usize,
  overflow: bool,
}

impl<'a> Writer<'a> {
  #[must_use]
  #[inline]
  pub fn new(buf: &'a mut [u8]) -> Self {
    let len = buf.len();
    // SAFETY: `[u8]` and `[MaybeUninit<u8>]` have identical memory layout, and `Writer`
    // only ever writes initialized bytes through `&mut [MaybeUninit<u8>]`.
    let uninit =
      unsafe { slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<MaybeUninit<u8>>(), len) };
    Self {
      buf: uninit,
      pos: 0,
      overflow: false,
    }
  }

  /// Creates a cursor directly over uninitialized capacity without zero-filling first.
  #[must_use]
  #[inline]
  pub fn from_uninit(buf: &'a mut [MaybeUninit<u8>]) -> Self {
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
    // SAFETY: every write method initializes `0..self.pos` before advancing `self.pos`.
    unsafe { slice::from_raw_parts(self.buf.as_ptr().cast::<u8>(), self.pos) }
  }

  #[must_use]
  #[inline]
  pub fn finish(self) -> &'a mut [u8] {
    // SAFETY: every write method initializes `0..self.pos` before advancing `self.pos`.
    unsafe { slice::from_raw_parts_mut(self.buf.as_mut_ptr().cast::<u8>(), self.pos) }
  }

  #[inline]
  fn take(&mut self, n: usize) -> Result<&mut [MaybeUninit<u8>]> {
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
    self.take(n)?.fill(MaybeUninit::new(0));
    Ok(start)
  }

  #[inline]
  pub fn u8(&mut self, value: u8) -> Result<()> {
    self.take(1)?[0].write(value);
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
    // SAFETY: `self.take(need)` returned a slice of exact length `need == encoded_len(value)`.
    unsafe {
      varint::write_uninit_exact(value, slot, need);
    }
    Ok(())
  }

  /// Writes an RFC 9000 QUIC VarInt (2-bit length prefix) into the cursor.
  #[inline]
  pub fn quic_varint(&mut self, value: u64) -> Result<()> {
    if value < (1 << 6) {
      self.u8(value as u8)
    } else if value < (1 << 14) {
      self.u16_be((value as u16) | 0x4000)
    } else if value < (1 << 30) {
      self.u32_be((value as u32) | 0x8000_0000)
    } else if value <= varint::QUIC_MAX {
      self.u64_be(value | 0xC000_0000_0000_0000)
    } else {
      Err(Error::VarintOverflow)
    }
  }

  #[inline]
  pub fn buf(&mut self, value: &[u8]) -> Result<()> {
    let slot = self.take(value.len())?;
    // SAFETY: `slot.len() == value.len()` and mutable borrow of `self.buf` cannot overlap `value`.
    unsafe {
      ptr::copy_nonoverlapping(value.as_ptr(), slot.as_mut_ptr().cast::<u8>(), value.len());
    }
    Ok(())
  }

  #[inline]
  pub fn advance(&mut self, n: usize) -> Result<()> {
    self.reserve(n).map(|_| ())
  }

  #[inline]
  fn fill_at(&mut self, at: usize, src: &[u8]) -> Result<()> {
    let end = at.checked_add(src.len()).ok_or(Error::BufferFull)?;
    let slot = self
      .buf
      .get_mut(..self.pos)
      .and_then(|written| written.get_mut(at..end))
      .ok_or(Error::BufferFull)?;
    // SAFETY: `slot` and `src` have the same length and cannot overlap
    // (`slot` borrows `self.buf` mutably while `src` is a caller slice).
    unsafe {
      ptr::copy_nonoverlapping(src.as_ptr(), slot.as_mut_ptr().cast::<u8>(), src.len());
    }
    Ok(())
  }

  #[inline]
  pub fn fill_u16_be(&mut self, at: usize, value: u16) -> Result<()> {
    self.fill_at(at, &value.to_be_bytes())
  }

  #[inline]
  pub fn fill_u32_be(&mut self, at: usize, value: u32) -> Result<()> {
    self.fill_at(at, &value.to_be_bytes())
  }
}
