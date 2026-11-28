use std::future::Future;

use bytes::BytesMut;

use crate::{
  addr::{LinkAddr, LinkMeta, RxMeta},
  error::Result,
};

/// Pooled owned byte buffer handed back to callers across completion-style async I/O.
pub trait OwnedBuf: Sized + 'static {
  fn as_slice(&self) -> &[u8];

  fn as_mut_slice(&mut self) -> &mut [u8];

  fn len(&self) -> usize {
    self.as_slice().len()
  }

  fn is_empty(&self) -> bool {
    self.as_slice().is_empty()
  }

  fn clear(&mut self);

  fn copy_from(&mut self, src: &[u8]);

  /// Fallible [`Self::copy_from`]: returns `false` when the destination cannot
  /// hold all of `src`. On `false` the contents are unspecified and the caller
  /// must report a size error instead of sending a truncated frame.
  #[inline]
  fn try_copy_from(&mut self, src: &[u8]) -> bool {
    self.copy_from(src);
    self.len() == src.len()
  }

  fn truncate(&mut self, len: usize);

  fn capacity(&self) -> usize;

  /// Ensures capacity for at least `cap` bytes, growing in place if supported.
  #[inline]
  fn ensure_cap(&mut self, cap: usize) -> bool {
    self.capacity() >= cap
  }

  /// Leading headroom currently reserved ahead of initialized payload bytes.
  #[inline]
  fn headroom(&self) -> usize {
    0
  }

  /// Reserves `head` leading headroom bytes followed by `cap` writable payload bytes.
  #[inline]
  fn reserve_head(&mut self, _head: usize, _cap: usize) {}

  /// Advances the front read cursor by `n` bytes without copying when supported.
  #[inline]
  fn advance(&mut self, n: usize) {
    let len = self.len();
    self.copy_within_front(n.min(len), len);
  }

  /// Reclaims `n` leading headroom bytes ahead of `as_slice()` in O(1) if available.
  #[inline]
  fn unadvance(&mut self, _n: usize) -> bool {
    false
  }

  /// Shifts `start..end` to offset `0` in-place and truncates to `end - start`.
  #[inline]
  fn copy_within_front(&mut self, start: usize, end: usize) {
    let len = end.saturating_sub(start);
    self.as_mut_slice().copy_within(start..end, 0);
    self.truncate(len);
  }

  /// Prepends `prefix` ahead of existing initialized bytes in-place.
  ///
  /// Returns `false` without mutating the buffer when the prefix does not fit
  /// in the remaining capacity. Callers must treat `false` as a fatal size
  /// error, never as permission to continue with a partially written frame.
  /// This is fallible because the workspace builds with
  /// `panic = "immediate-abort"`, so an oversized ingress frame must not abort.
  fn prepend(&mut self, prefix: &[u8]) -> bool;
}

impl OwnedBuf for Vec<u8> {
  #[inline]
  fn as_slice(&self) -> &[u8] {
    self
  }

  #[inline]
  fn as_mut_slice(&mut self) -> &mut [u8] {
    self
  }

  #[inline]
  fn clear(&mut self) {
    Vec::clear(self);
  }

  #[inline]
  fn copy_from(&mut self, src: &[u8]) {
    Vec::clear(self);
    self.extend_from_slice(src);
  }

  #[inline]
  fn truncate(&mut self, len: usize) {
    Vec::truncate(self, len);
  }

  #[inline]
  fn capacity(&self) -> usize {
    Vec::capacity(self)
  }

  #[inline]
  fn ensure_cap(&mut self, cap: usize) -> bool {
    if Vec::capacity(self) < cap {
      self.reserve(cap - Vec::len(self));
    }
    true
  }

  #[inline]
  fn prepend(&mut self, prefix: &[u8]) -> bool {
    let old_len = self.len();
    let p_len = prefix.len();
    let Some(new_len) = old_len.checked_add(p_len) else {
      return false;
    };
    self.resize(new_len, 0);
    self.copy_within(0..old_len, p_len);
    self[..p_len].copy_from_slice(prefix);
    true
  }
}

/// Zero-copy ownership-passing async carrier link (UDP, framed TCP, relay, or simulator).
///
/// The RPITIT futures carry no `Send` bound so thread-per-core `qio` reactors
/// avoid cross-thread synchronization on the hot path.
pub trait AsyncLink<B: OwnedBuf> {
  fn meta(&self) -> &LinkMeta;

  /// Required TX header headroom in bytes so callers can pre-reserve space before encoding.
  #[inline]
  fn tx_headroom(&self) -> usize {
    0
  }

  /// Seals an encoded buffer in place once, reclaiming pre-reserved headroom if present.
  #[inline]
  fn seal_tx_buf(&self, _buf: &mut B) -> Result<()> {
    Ok(())
  }

  /// Sends a buffer already prepared by [`Self::seal_tx_buf`].
  fn send_prepared_to(&self, dst: &LinkAddr, buf: B) -> impl Future<Output = (Result<usize>, B)> {
    self.send_to(dst, buf)
  }

  /// Non-blocking send of one buffer already prepared by [`Self::seal_tx_buf`].
  #[inline]
  fn try_send_prepared_to(&self, dst: &LinkAddr, buf: &[u8]) -> Option<Result<usize>> {
    self.try_send_to(dst, buf)
  }

  /// Vectored GSO send of segments already prepared by [`Self::seal_tx_buf`].
  #[inline]
  fn try_send_prepared_gso(
    &self,
    dst: &LinkAddr,
    seg_li: &[&[u8]],
    seg_len: u16,
  ) -> Option<Result<usize>> {
    self.try_send_gso_vectored(dst, seg_li, seg_len)
  }

  /// Batch non-blocking `sendmmsg` send of buffers already prepared by [`Self::seal_tx_buf`].
  #[inline]
  fn try_send_prepared_mmsg(&self, dst: &LinkAddr, pkt_li: &[&[u8]]) -> Option<Result<usize>> {
    self.try_send_mmsg(dst, pkt_li)
  }

  /// Sends initialized bytes of `buf` to `dst`, returning `(result, buf)` so the
  /// caller immediately recycles `buf` back into its slab pool.
  fn send_to(&self, dst: &LinkAddr, buf: B) -> impl Future<Output = (Result<usize>, B)>;

  /// Receives one message/datagram into `buf`, returning `((len, src), buf)`.
  fn recv_from(&self, buf: B) -> impl Future<Output = (Result<(usize, LinkAddr)>, B)>;

  /// Receives one message/datagram into `buf` along with kernel offload and ECN metadata.
  fn recv_meta_from(&self, buf: B) -> impl Future<Output = (Result<RxMeta>, B)> {
    async move {
      let (res, buf) = self.recv_from(buf).await;
      (
        res.map(|(len, src)| RxMeta {
          len,
          src,
          gso_seg: 0,
          ecn: 0,
        }),
        buf,
      )
    }
  }

  /// Receives one message into a caller-owned `BytesMut` whose capacity is
  /// exposed as uninitialized storage, avoiding a page copy on the first
  /// completion. Links that cannot receive into `BytesMut` report
  /// [`crate::Error::Unsupported`] and leave the buffer untouched. The
  /// buffer must have at least the link MTU plus headroom in capacity; a
  /// datagram that does not fit reports [`crate::Error::MsgTooLarge`] instead
  /// of delivering a truncated payload. On success `len` is the received byte
  /// count; on error the caller must treat the contents as unspecified and may
  /// reuse the allocation by capacity.
  fn recv_meta_bytes(&self, buf: BytesMut) -> impl Future<Output = (Result<RxMeta>, BytesMut)> {
    async move { (Err(crate::Error::Unsupported), buf) }
  }

  /// Fast non-blocking send bypassing async op overhead when space is free;
  /// returns `None` on `WouldBlock` or when the carrier is async-only.
  fn try_send_to(&self, _dst: &LinkAddr, _buf: &[u8]) -> Option<Result<usize>> {
    None
  }

  /// Non-blocking datagram receive for draining queued kernel packets; returns
  /// `None` on `WouldBlock` or when unsupported.
  fn try_recv_from(&self, _buf: &mut [u8]) -> Option<Result<(usize, LinkAddr)>> {
    None
  }

  /// Vectored kernel UDP GSO coalesced send of segments sharing `seg_len`;
  /// returns `None` on `WouldBlock`, latch-off, or unsupported carriers.
  fn try_send_gso_vectored(
    &self,
    _dst: &LinkAddr,
    _seg_li: &[&[u8]],
    _seg_len: u16,
  ) -> Option<Result<usize>> {
    None
  }

  /// Batch non-blocking datagram send (`sendmmsg` on Linux); returns the accepted
  /// packet count. `None` means `WouldBlock` or an unsupported carrier.
  fn try_send_mmsg(&self, _dst: &LinkAddr, _pkt_li: &[&[u8]]) -> Option<Result<usize>> {
    None
  }

  /// Batch non-blocking datagram receive (`recvmmsg` on Linux) into `buf_li`, filling `out_li`.
  /// `None` means the carrier does not support batch receive, whereas `Some(Ok(0))`
  /// reports `WouldBlock` (no queued datagrams).
  /// An implementation may drop a truncated datagram and compact the survivors
  /// into the leading slots, so `out_li[..n]` always pairs with `buf_li[..n]`.
  /// Every destination must hold one link-MTU datagram; a shorter slot reports
  /// `MsgTooLarge` rather than silently dropping a survivor.
  fn try_recv_mmsg(
    &self,
    _buf_li: &mut [&mut [u8]],
    _out_li: &mut [RxMeta],
  ) -> Option<Result<usize>> {
    None
  }

  fn gso_enabled(&self) -> bool {
    false
  }
}
