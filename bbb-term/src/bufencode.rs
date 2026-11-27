//! Reusable-buffer encoding helper shared by the diff and SSP wire writers.
//!
//! Both paths re-encode into long-lived buffers on every frame, so the retry loop that
//! grows a buffer on [`CodecError::BufferFull`] lives here instead of being duplicated.

use mpath_codec::{Error as CodecError, Result as CodecResult, Writer};

/// Encodes into `buf` with at least `min_cap` capacity, growing while the encoder reports
/// [`CodecError::BufferFull`] and leaving `buf` empty on any other error.
pub fn encode_buf_with<F>(buf: &mut Vec<u8>, min_cap: usize, mut f: F)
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
        return;
      }
      Err(CodecError::BufferFull) => {
        buf.clear();
        let next_cap = buf.capacity().saturating_mul(2).max(min_cap);
        buf.reserve(next_cap);
      }
      Err(_) => {
        buf.clear();
        return;
      }
    }
  }
}
