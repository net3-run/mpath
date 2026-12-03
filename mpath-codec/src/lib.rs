//! Minimal hand-written binary codec for `mpath`.

mod error;
mod reader;
pub mod varint;
mod writer;

use std::str::from_utf8;

#[cfg(feature = "bytes")]
use bytes::Bytes;
pub use error::{Error, Result};
pub use reader::Reader;
pub use writer::Writer;

// The extra 4 bytes reserve room for `encode_u32_framed` length prefixes when
// the frame body itself is exactly 32 MiB.
const ENCODE_CAP_MAX: usize = 32 * 1024 * 1024 + 4;

/// Hand-written big-endian wire encoding with canonical unsigned LEB128 varints.
pub trait Encode {
  fn encode(&self, w: &mut Writer<'_>) -> Result<()>;
}

/// Hand-written zero-copy-friendly wire decoding.
pub trait Decode<'de>: Sized {
  fn decode(r: &mut Reader<'de>) -> Result<Self>;
}

macro_rules! impl_int {
  ($ty:ty, $write:ident, $read:ident) => {
    impl Encode for $ty {
      #[inline]
      fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
        w.$write(*self)
      }
    }

    impl<'de> Decode<'de> for $ty {
      #[inline]
      fn decode(r: &mut Reader<'de>) -> Result<Self> {
        r.$read()
      }
    }
  };
}

impl_int!(u8, u8, u8);
impl_int!(u16, u16_be, u16_be);
impl_int!(i16, i16_be, i16_be);
impl_int!(u32, u32_be, u32_be);
impl_int!(i32, i32_be, i32_be);
impl_int!(u64, u64_be, u64_be);
impl_int!(i64, i64_be, i64_be);
impl_int!(u128, u128_be, u128_be);

impl Encode for bool {
  #[inline]
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    w.bool(*self)
  }
}

impl<'de> Decode<'de> for bool {
  #[inline]
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    r.bool()
  }
}

impl Encode for [u8] {
  #[inline]
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    w.varint(self.len() as u64)?;
    w.buf(self)
  }
}

impl Encode for &[u8] {
  #[inline]
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    (*self).encode(w)
  }
}

impl Encode for Vec<u8> {
  #[inline]
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    self.as_slice().encode(w)
  }
}

impl<'de> Decode<'de> for &'de [u8] {
  #[inline]
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    let len = usize::try_from(r.varint()?).map_err(|_| Error::Truncated)?;
    r.take(len)
  }
}

impl<'de> Decode<'de> for Vec<u8> {
  #[inline]
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    Ok(<&[u8]>::decode(r)?.to_vec())
  }
}

impl Encode for str {
  #[inline]
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    self.as_bytes().encode(w)
  }
}

impl Encode for &str {
  #[inline]
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    (*self).encode(w)
  }
}

impl Encode for String {
  #[inline]
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    self.as_str().encode(w)
  }
}

impl<'de> Decode<'de> for &'de str {
  #[inline]
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    let raw = <&[u8]>::decode(r)?;
    from_utf8(raw).map_err(|_| Error::Utf8)
  }
}

impl<'de> Decode<'de> for String {
  #[inline]
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    Ok(<&str>::decode(r)?.to_owned())
  }
}

impl<const N: usize> Encode for [u8; N] {
  #[inline]
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    w.buf(self)
  }
}

impl<'de, const N: usize> Decode<'de> for [u8; N] {
  #[inline]
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    r.array()
  }
}

impl<T: Encode> Encode for Option<T> {
  #[inline]
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    match self {
      None => w.u8(0),
      Some(val) => {
        w.u8(1)?;
        val.encode(w)
      }
    }
  }
}

impl<'de, T: Decode<'de>> Decode<'de> for Option<T> {
  #[inline]
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    match r.u8()? {
      0 => Ok(None),
      1 => Ok(Some(T::decode(r)?)),
      _ => Err(Error::Enum),
    }
  }
}

impl<A: Encode, B: Encode> Encode for (A, B) {
  #[inline]
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    self.0.encode(w)?;
    self.1.encode(w)
  }
}

impl<'de, A: Decode<'de>, B: Decode<'de>> Decode<'de> for (A, B) {
  #[inline]
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    Ok((A::decode(r)?, B::decode(r)?))
  }
}

#[cfg(feature = "bytes")]
impl Encode for Bytes {
  #[inline]
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    self.as_ref().encode(w)
  }
}

#[cfg(feature = "bytes")]
impl<'de> Decode<'de> for Bytes {
  #[inline]
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    Ok(Self::copy_from_slice(<&[u8]>::decode(r)?))
  }
}

/// Decodes `T` from the full `raw` slice, rejecting any trailing bytes.
#[inline]
pub fn decode_exact<'de, T: Decode<'de>>(raw: &'de [u8]) -> Result<T> {
  let mut r = Reader::new(raw);
  let val = T::decode(&mut r)?;
  if !r.is_empty() {
    return Err(Error::Trailing);
  }
  Ok(val)
}

/// Encodes at most `max_len` elements of `slice` prefixed by a varint count.
#[inline]
pub fn encode_slice<T: Encode>(w: &mut Writer<'_>, slice: &[T], max_len: usize) -> Result<()> {
  if slice.len() > max_len {
    return Err(Error::BufferFull);
  }
  w.varint(u64::try_from(slice.len()).map_err(|_| Error::BufferFull)?)?;
  for item in slice {
    item.encode(w)?;
  }
  Ok(())
}

/// Default pre-allocated capacity cap for unbounded vector decoding.
const DECODE_VEC_INIT_CAP: usize = 4096;

/// Decodes a varint-prefixed vector bounded by both `max_len` and remaining bytes.
#[inline]
pub fn decode_vec_bounded<'de, T: Decode<'de>>(
  r: &mut Reader<'de>,
  max_len: usize,
) -> Result<Vec<T>> {
  let raw_cnt = r.varint()?;
  let cnt = usize::try_from(raw_cnt).map_err(|_| Error::Truncated)?;
  if cnt > max_len || cnt > r.remaining() {
    return Err(Error::Truncated);
  }
  let mut out = Vec::with_capacity(cnt.min(DECODE_VEC_INIT_CAP));
  for _ in 0..cnt {
    out.push(T::decode(r)?);
  }
  Ok(out)
}

/// Encodes a slice of `Encode` items prefixed by a varint element count.
#[inline]
pub fn encode_vec<T: Encode>(w: &mut Writer<'_>, li: &[T]) -> Result<()> {
  encode_slice(w, li, usize::MAX)
}

/// Decodes a varint-length-prefixed `Vec<T>`, bounded only by remaining bytes.
#[inline]
pub fn decode_vec<'de, T: Decode<'de>>(r: &mut Reader<'de>) -> Result<Vec<T>> {
  decode_vec_bounded(r, r.remaining())
}

/// Encodes via [`Writer`] directly into uninitialized `Vec<u8>` capacity without zero-filling.
pub fn encode_vec_uninit<F>(cap: usize, f: F) -> Result<Vec<u8>>
where
  F: FnOnce(&mut Writer<'_>) -> Result<()>,
{
  let mut buf = Vec::with_capacity(cap);
  let mut w = Writer::from_uninit(buf.spare_capacity_mut());
  f(&mut w)?;
  let len = w.position();
  // SAFETY: `Writer` initializes `0..len` before returning `position() == len <= buf.capacity()`.
  unsafe { buf.set_len(len) };
  Ok(buf)
}

fn encode_growing<F>(init_cap: usize, mut encode_fn: F) -> Result<Vec<u8>>
where
  F: FnMut(&mut Writer<'_>) -> Result<()>,
{
  let mut cap = init_cap.clamp(64, ENCODE_CAP_MAX);
  loop {
    let mut buf = Vec::with_capacity(cap);
    let mut w = Writer::from_uninit(buf.spare_capacity_mut());
    match encode_fn(&mut w) {
      Ok(()) => {
        let len = w.position();
        // SAFETY: `Writer` initialized `0..len` and `len <= buf.capacity()`.
        unsafe { buf.set_len(len) };
        return Ok(buf);
      }
      Err(Error::BufferFull) if cap < ENCODE_CAP_MAX && w.is_overflow() => {
        cap = cap.saturating_mul(2).min(ENCODE_CAP_MAX);
      }
      Err(err) => return Err(err),
    }
  }
}

/// Encodes `val` into a freshly allocated `Vec<u8>`, growing on `BufferFull`.
pub fn encode_to_vec<T: Encode>(val: &T, init_cap: usize) -> Result<Vec<u8>> {
  encode_growing(init_cap, |w| val.encode(w))
}

/// Encodes `[u32_be payload_len | val]` directly into one buffer with zero extra copy.
pub fn encode_u32_framed<T: Encode>(val: &T, init_cap: usize) -> Result<Vec<u8>> {
  encode_growing(init_cap.saturating_add(4), |w| {
    w.reserve(4)?;
    val.encode(w)?;
    let total = w.position();
    let body_len = total
      .checked_sub(4)
      .and_then(|n| u32::try_from(n).ok())
      .ok_or(Error::BufferFull)?;
    w.fill_u32_be(0, body_len)
  })
}
