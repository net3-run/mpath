//! Vectored batching for queued write frames.
//!
//! The PTY master and child-stdin writers both hold a `VecDeque<Bytes>` of frames produced in
//! one tick (keystrokes, pasted input, exec stdin) and used to issue one `write` syscall per
//! frame. Adjacent frames can share a single `writev` call, which preserves order and leaves the
//! queue's drain semantics untouched: a lone frame still costs exactly one write, so batching
//! never adds latency. Each syscall carries at most `mtu` bytes, so `N` queued bytes cost at
//! most `ceil(N / mtu)` writes.

use std::{
  collections::VecDeque,
  io::{self, IoSlice},
};

use bytes::{Buf, Bytes};

/// Maximum frame slices per vectored write, well below every platform's `IOV_MAX`.
pub const MAX_BATCH_SLICE: usize = 16;

/// Default byte budget for one batched write (Linux pipe capacity, and far above a PTY's
/// canonical input line).
pub const WRITE_BATCH_BYTES: usize = 64 * 1024;

/// A byte-stream sink that can accept several adjacent frame slices in one syscall.
pub trait BatchSink {
  fn write_vectored(&mut self, slice_li: &mut [IoSlice<'_>]) -> io::Result<usize>;
}

/// Result of [`flush_batch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlushOutcome {
  /// The queue is empty.
  Drained,
  /// The sink would block; the queue keeps the unwritten remainder.
  WouldBlock,
  /// The sink failed; the queue was cleared, matching the writers' previous drop-on-error rule.
  Failed,
}

/// Drains `queue` into `sink` with one vectored write per `mtu` bytes, preserving frame order.
///
/// Empty frames are discarded. A single non-empty frame is written by exactly one call.
pub fn flush_batch<S: BatchSink>(
  sink: &mut S,
  queue: &mut VecDeque<Bytes>,
  mtu: usize,
) -> FlushOutcome {
  let mtu = mtu.max(1);
  loop {
    while queue.front().is_some_and(Bytes::is_empty) {
      queue.pop_front();
    }
    if queue.is_empty() {
      return FlushOutcome::Drained;
    }
    let mut slice_li = [IoSlice::new(&[]); MAX_BATCH_SLICE];
    let mut slice_cnt = 0usize;
    let mut budget = mtu;
    for frame in queue.iter() {
      if slice_cnt == MAX_BATCH_SLICE || budget == 0 {
        break;
      }
      if frame.is_empty() {
        continue;
      }
      let take = frame.len().min(budget);
      slice_li[slice_cnt] = IoSlice::new(&frame[..take]);
      slice_cnt += 1;
      budget -= take;
    }
    match sink.write_vectored(&mut slice_li[..slice_cnt]) {
      Ok(0) => {
        queue.clear();
        return FlushOutcome::Failed;
      }
      Ok(mut written) => {
        while written > 0 {
          let Some(front) = queue.front_mut() else {
            break;
          };
          if written >= front.len() {
            written -= front.len();
            queue.pop_front();
          } else {
            front.advance(written);
            written = 0;
          }
        }
      }
      Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
      Err(err) if err.kind() == io::ErrorKind::WouldBlock => return FlushOutcome::WouldBlock,
      Err(_) => {
        queue.clear();
        return FlushOutcome::Failed;
      }
    }
  }
}

#[cfg(unix)]
mod unix {
  use std::{
    io::{self, IoSlice},
    os::fd::RawFd,
  };

  use super::BatchSink;

  /// [`BatchSink`] over an owned-by-caller non-blocking fd (`writev`).
  pub struct FdBatchSink {
    fd: RawFd,
  }

  impl FdBatchSink {
    #[must_use]
    pub const fn new(fd: RawFd) -> Self {
      Self { fd }
    }
  }

  impl BatchSink for FdBatchSink {
    fn write_vectored(&mut self, slice_li: &mut [IoSlice<'_>]) -> io::Result<usize> {
      let cnt =
        i32::try_from(slice_li.len()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
      // SAFETY: `IoSlice` is ABI-compatible with `iovec`, and the slices borrow live frame bytes
      // for the duration of the call.
      let n = unsafe { libc::writev(self.fd, slice_li.as_ptr().cast::<libc::iovec>(), cnt) };
      if n < 0 {
        Err(io::Error::last_os_error())
      } else {
        Ok(n as usize)
      }
    }
  }
}

#[cfg(unix)]
pub use unix::FdBatchSink;
