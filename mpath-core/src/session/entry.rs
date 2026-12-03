use std::{mem, time::Instant};

use bytes::Bytes;

use super::{
  MpSession, rx,
  tx::{self, TxSink},
  tx_sched,
};
use crate::error::Result;

struct ScratchSink<'a, F: FnMut(usize, &[u8]) -> usize> {
  buf: &'a mut Vec<u8>,
  out: &'a mut F,
}

impl<F: FnMut(usize, &[u8]) -> usize> TxSink for ScratchSink<'_, F> {
  #[inline]
  fn acquire(&mut self, _path_id: usize, cap: usize) -> Option<&mut [u8]> {
    if self.buf.len() < cap {
      self.buf.resize(cap, 0);
    }
    Some(&mut self.buf[..cap])
  }

  #[inline]
  fn commit(&mut self, path_id: usize, len: usize) -> bool {
    (self.out)(path_id, &self.buf[..len]) != 0
  }
}

impl MpSession {
  pub fn on_datagram(&mut self, path_id: usize, data: &[u8], now: Instant) -> Result<usize> {
    rx::on_datagram(self, path_id, data, None, 0, now)
  }

  pub fn on_datagram_bytes(&mut self, path_id: usize, data: Bytes, now: Instant) -> Result<usize> {
    rx::on_datagram(self, path_id, &data, Some(&data), 0, now)
  }

  /// Datagram ingress carrying the received IP ECN codepoint (`0..=3`).
  pub fn on_datagram_ecn(
    &mut self,
    path_id: usize,
    data: &[u8],
    ecn: u8,
    now: Instant,
  ) -> Result<usize> {
    rx::on_datagram(self, path_id, data, None, ecn, now)
  }

  /// Owned-buffer datagram ingress carrying the received IP ECN codepoint.
  pub fn on_datagram_bytes_ecn(
    &mut self,
    path_id: usize,
    data: Bytes,
    ecn: u8,
    now: Instant,
  ) -> Result<usize> {
    rx::on_datagram(self, path_id, &data, Some(&data), ecn, now)
  }

  pub fn poll_transmit_into(&mut self, now: Instant, sink: &mut impl TxSink) -> usize {
    tx::poll_transmit(self, now, sink)
  }

  pub fn poll_transmit(
    &mut self,
    now: Instant,
    out: &mut impl FnMut(usize, &[u8]) -> usize,
  ) -> usize {
    let mut scratch = mem::take(&mut self.scratch);
    let mut sink = ScratchSink {
      buf: &mut scratch,
      out,
    };
    let n = tx::poll_transmit(self, now, &mut sink);
    self.scratch = scratch;
    n
  }

  #[must_use]
  pub fn next_timer(&self, now: Instant) -> Option<Instant> {
    tx_sched::next_timer(self, now)
  }
}
