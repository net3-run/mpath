//! Reusable-buffer encoding helper shared by the diff and SSP wire writers.
//!
//! Both paths re-encode into long-lived buffers on every frame, so the retry loop that
//! grows a buffer on [`CodecError::BufferFull`] lives here instead of being duplicated.

use bytes::BytesMut;
use mpath_codec::{Error as CodecError, Result as CodecResult, Writer};

/// Initial capacity for the reusable diff and frame buffers.
pub const ENCODE_BUF_MIN: usize = 4096;

/// Appends decimal ASCII representation of `val` onto `out` without allocation.
#[inline]
pub(crate) fn push_u16_dec(out: &mut Vec<u8>, mut val: u16) {
  let mut buf = [0u8; 5];
  let mut idx = buf.len();
  loop {
    idx -= 1;
    buf[idx] = b'0' + (val % 10) as u8;
    val /= 10;
    if val == 0 {
      break;
    }
  }
  out.extend_from_slice(&buf[idx..]);
}

/// Result of feeding one continuation byte into [`Utf8Acc`].
pub(crate) enum Utf8Step {
  Pending,
  Complete(Option<char>),
  InvalidLead,
}

/// Incremental UTF-8 scalar accumulator shared by the VT parser and predictor.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Utf8Acc {
  buf: [u8; 4],
  len: u8,
  need: u8,
}

impl Utf8Acc {
  #[must_use]
  #[inline]
  pub const fn is_pending(&self) -> bool {
    self.need > 0
  }

  #[inline]
  pub fn reset(&mut self) {
    self.len = 0;
    self.need = 0;
  }

  /// Starts a multi-byte UTF-8 sequence if `b` is a valid leading byte (`>= 0xC0`).
  #[inline]
  pub fn start(&mut self, b: u8) -> bool {
    let need = if (b & 0xE0) == 0xC0 {
      2
    } else if (b & 0xF0) == 0xE0 {
      3
    } else if (b & 0xF8) == 0xF0 {
      4
    } else {
      0
    };
    if need == 0 {
      return false;
    }
    self.buf[0] = b;
    self.len = 1;
    self.need = need;
    true
  }

  /// Feeds one byte while `is_pending()` is true.
  #[inline]
  pub fn push_cont(&mut self, b: u8) -> Utf8Step {
    if (b & 0xC0) != 0x80 {
      self.reset();
      return Utf8Step::InvalidLead;
    }
    let idx = usize::from(self.len);
    self.buf[idx] = b;
    self.len += 1;
    if self.len < self.need {
      return Utf8Step::Pending;
    }
    let byte_len = usize::from(self.len);
    self.reset();
    let ch = str::from_utf8(&self.buf[..byte_len])
      .ok()
      .and_then(|s| s.chars().next());
    Utf8Step::Complete(ch)
  }
}

/// Encodes into `buf` with at least `min_cap` capacity, growing while the encoder reports
/// [`CodecError::BufferFull`]. Any other error is returned with `buf` left empty: callers must not
/// ship the result as if it were a valid frame.
pub fn encode_buf_with<F>(buf: &mut Vec<u8>, min_cap: usize, mut f: F) -> CodecResult<()>
where
  F: FnMut(&mut Writer<'_>) -> CodecResult<()>,
{
  buf.clear();
  if buf.capacity() < min_cap {
    buf.reserve(min_cap);
  }
  loop {
    let mut w = Writer::from_uninit(buf.spare_capacity_mut());
    match f(&mut w) {
      Ok(()) => {
        let len = w.position();
        // SAFETY: `Writer` initialized every byte in `0..len` of the spare capacity.
        unsafe { buf.set_len(len) };
        return Ok(());
      }
      Err(CodecError::BufferFull) => {
        buf.clear();
        let next_cap = buf.capacity().saturating_mul(2).max(min_cap);
        buf.reserve(next_cap);
      }
      Err(err) => {
        buf.clear();
        return Err(err);
      }
    }
  }
}

/// [`encode_buf_with`] for a reusable [`BytesMut`], so the encoded datagram can be handed to the
/// network without an extra copy: callers split off the written prefix and freeze it.
pub fn encode_bytes_mut_with<F>(buf: &mut BytesMut, min_cap: usize, mut f: F) -> CodecResult<()>
where
  F: FnMut(&mut Writer<'_>) -> CodecResult<()>,
{
  buf.clear();
  if buf.capacity() < min_cap {
    buf.reserve(min_cap);
  }
  loop {
    let mut w = Writer::from_uninit(buf.spare_capacity_mut());
    match f(&mut w) {
      Ok(()) => {
        let len = w.position();
        // SAFETY: `Writer` initialized every byte in `0..len` of the spare capacity.
        unsafe { buf.set_len(len) };
        return Ok(());
      }
      Err(CodecError::BufferFull) => {
        buf.clear();
        let next_cap = buf.capacity().saturating_mul(2).max(min_cap);
        buf.reserve(next_cap);
      }
      Err(err) => {
        buf.clear();
        return Err(err);
      }
    }
  }
}
