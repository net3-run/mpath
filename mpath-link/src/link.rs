#[cfg(unix)]
use std::os::fd::RawFd;

use crate::{
  addr::{LinkAddr, LinkId, LinkMeta, LinkRecvMeta, RxSlot},
  error::{Error, Result},
};

/// Raw pollable handle handed to event loops: a unix `RawFd`.
#[cfg(unix)]
pub type PollFd = RawFd;

/// Cfg-safe placeholder so `poll_fd` stays in the trait on non-unix targets.
#[cfg(not(unix))]
pub type PollFd = i64;

/// Minimal synchronous non-blocking/`poll`-able datagram link.
///
/// Every method is `try_*`: it never sleeps. `try_send` reports a full
/// outgoing queue as `Error::Io(WouldBlock)`; `try_recv` reports an empty
/// incoming queue as `Ok(None)`. Batch variants stop early on `WouldBlock`
/// once at least one packet was moved, so a short count is a normal result.
///
/// Object-safe by construction: use `&mut dyn DatagramLink` for heterogeneous
/// links or `L: DatagramLink` generics for zero-overhead dispatch.
pub trait DatagramLink {
  /// Static description filled once at bind time.
  fn meta(&self) -> &LinkMeta;

  /// Fd to poll for readability when the link is fd-backed; `None` otherwise.
  fn poll_fd(&self) -> Option<PollFd>;

  /// Queues one datagram; returns the accepted byte count (`pkt.len()`).
  fn try_send(&mut self, dst: &LinkAddr, pkt: &[u8]) -> Result<usize>;

  /// Queues `pkt_li` as separate datagrams; returns the packet count queued.
  fn try_send_batch(&mut self, dst: &LinkAddr, pkt_li: &[&[u8]]) -> Result<usize> {
    let mut sent = 0;
    for pkt in pkt_li {
      match self.try_send(dst, pkt) {
        Ok(_) => sent += 1,
        Err(err) if err.is_would_block() && sent > 0 => break,
        Err(err) => return Err(err),
      }
    }
    Ok(sent)
  }

  /// Queues `buf` as `seg_len`-sized datagrams in one call; returns the
  /// segment count queued. Implementations without kernel GSO must degrade
  /// to a segmented batch send without dropping flow data.
  fn try_send_gso(&mut self, dst: &LinkAddr, buf: &[u8], seg_len: u16) -> Result<usize> {
    if seg_len == 0 {
      return Err(Error::SegLen);
    }
    let pkt_li: Vec<&[u8]> = buf.chunks(usize::from(seg_len)).collect();
    self.try_send_batch(dst, &pkt_li)
  }

  /// Pops one datagram into `buf`; `Ok(None)` when nothing is queued.
  fn try_recv(&mut self, buf: &mut [u8]) -> Result<Option<(usize, LinkAddr, LinkRecvMeta)>>;

  /// Fills `out` with queued datagrams; returns the slot count filled.
  fn try_recv_batch(&mut self, out: &mut [RxSlot<'_>]) -> Result<usize> {
    let mut cnt = 0;
    for slot in out {
      match self.try_recv(&mut *slot.buf) {
        Ok(Some((len, src, meta))) => {
          slot.src = src;
          slot.meta = LinkRecvMeta { len, ..meta };
          cnt += 1;
        }
        Ok(None) => break,
        Err(err) if err.is_would_block() && cnt > 0 => break,
        Err(err) => return Err(err),
      }
    }
    Ok(cnt)
  }

  /// Sets the full TOS byte (DSCP + ECN) used for outgoing datagrams.
  fn set_tos_ecn(&mut self, dscp_ecn: u8) -> Result<()> {
    let _ = dscp_ecn;
    Err(Error::Unsupported)
  }

  /// Releases underlying resources; later I/O fails with `Error::Closed`.
  /// Idempotent.
  fn close(&mut self) {}
}

/// Creates links bound to a local address hint. The implementation fills the
/// effective local address (e.g. the chosen ephemeral port) into
/// `DatagramLink::meta().local`.
pub trait LinkFactory {
  type Link: DatagramLink;

  fn create(&self, id: LinkId, local: &LinkAddr) -> Result<Self::Link>;
}
