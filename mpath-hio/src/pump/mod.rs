mod rx;
mod tx;

use std::{io::ErrorKind, time::Instant};

use hio::udp::BATCH_CAP;
#[cfg(unix)]
use libc::{EBADF, EMSGSIZE};
use mpath_core::MpSession;
use mpath_link::{Error as LinkError, LinkCaps};
pub(crate) use rx::{DgramRxHandler, run_dgram_rx_loop};
pub(crate) use tx::{flush_queue_async, flush_queue_sync};

/// Pages preallocated per reactor `LocalSlabPool`.
pub(crate) const SLAB_PREALLOC: usize = 64;
/// Payload buffer cap for `UDP_GRO` batched socket receives (64 KiB).
pub(crate) const GRO_RX_CAP: usize = 65_536;
/// Contiguous arena chunk capacity for zero-copy inbound data slicing.
pub(crate) const RX_ARENA_CAP: usize = 32 * 1024;
/// Max non-blocking UDP datagrams drained per RX completion wakeup.
pub(crate) const RX_DRAIN_MAX: usize = 64;
/// Batch size for non-blocking `recvmmsg` / `sendmmsg` calls (matches `hio::udp::BATCH_CAP`).
pub(crate) const RX_MMSG_BATCH: usize = BATCH_CAP;
/// Bounded `recvmmsg` batch when `UDP_GRO` uses 64 KiB pages (8 * 64 KiB = 512 KiB per socket).
pub(crate) const GRO_MMSG_BATCH: usize = 8;
pub(crate) const TX_MMSG_BATCH: usize = BATCH_CAP;
/// Max UDP segments packed into a single Linux `UDP_SEGMENT` GSO send.
pub(crate) const GSO_SEG_MAX: usize = 44;
/// Total payload ceiling per GSO batch (matches Linux 64 KiB `UDP_SEGMENT` limit).
pub(crate) const GSO_BYTE_MAX: usize = 64_000;
/// Minimum datagram payload eligible for GSO coalescing.
pub(crate) const GSO_SEG_MIN: usize = 64;

#[cfg(windows)]
const WSAEMSGSIZE: i32 = 10040;

/// Outcome of one non-blocking transmit drain pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TxProgress {
  /// Every queued page was accepted by the carrier.
  Drained,
  /// The carrier cannot make progress without waiting.
  Blocked,
  /// The carrier reported an unrecoverable send error.
  Fatal,
}

/// True once every queued application write has been handed to the session and
/// the session has no buffered or unacknowledged bytes left.
pub(crate) fn tx_drained(session: &MpSession, pending_empty: bool) -> bool {
  pending_empty && !session.has_tx_backlog()
}

/// True when a deferred `close()` may proceed: the flush completed or its
/// grace deadline elapsed. Shared by the single-conn driver and the mux so
/// both carriers apply the same teardown policy.
pub(crate) fn close_due(
  session: &MpSession,
  pending_empty: bool,
  now: Instant,
  deadline: Instant,
) -> bool {
  now >= deadline || tx_drained(session, pending_empty)
}

/// True only when a socket error means the link/fd is permanently dead;
/// transient ICMP errors (`ECONNREFUSED`, `EMSGSIZE`, `EHOSTUNREACH`,
/// `EAGAIN`, `EINTR`) must never tear down an RX loop.
pub(crate) fn is_fatal_rx_err(err: &LinkError, is_reliable: bool) -> bool {
  match err {
    LinkError::Closed => true,
    LinkError::MsgTooLarge { .. } if is_reliable => true,
    LinkError::Io(io_err) => {
      #[cfg(unix)]
      let bad_fd = io_err.raw_os_error() == Some(EBADF);
      #[cfg(not(unix))]
      let bad_fd = false;
      let reliable_lost = is_reliable
        && matches!(
          io_err.kind(),
          ErrorKind::BrokenPipe
            | ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
            | ErrorKind::NotConnected
            | ErrorKind::UnexpectedEof
        );
      reliable_lost || bad_fd
    }
    _ => false,
  }
}

/// True when a non-fatal receive error already consumed the offending packet
/// and the next completion can be awaited immediately. Sleeping on a dropped
/// oversized datagram would throttle the socket to one packet per millisecond.
#[inline]
pub(crate) fn is_rx_retry_now(err: &LinkError) -> bool {
  matches!(err, LinkError::MsgTooLarge { .. })
    || matches!(
      err,
      LinkError::Io(io_err)
        if matches!(io_err.kind(), ErrorKind::Interrupted | ErrorKind::WouldBlock)
    )
}

/// Returns `true` when the kernel rejected an oversized datagram (`EMSGSIZE`).
#[inline]
pub(crate) fn is_emsgsize_err(err: &LinkError) -> bool {
  match err {
    LinkError::MsgTooLarge { .. } => true,
    LinkError::Io(io_err) => {
      #[cfg(unix)]
      {
        io_err.raw_os_error() == Some(EMSGSIZE)
      }
      #[cfg(windows)]
      {
        io_err.raw_os_error() == Some(WSAEMSGSIZE)
      }
      #[cfg(not(any(unix, windows)))]
      {
        let _ = io_err;
        false
      }
    }
    _ => false,
  }
}

/// Returns `true` when a transmit failure is permanently fatal for this carrier.
pub(crate) fn is_fatal_tx_err(err: &LinkError, is_reliable: bool) -> bool {
  match err {
    LinkError::Closed
    | LinkError::Unsupported
    | LinkError::Addr
    | LinkError::SegLen
    | LinkError::Config => true,
    LinkError::Io(io_err) if is_reliable => {
      #[cfg(unix)]
      let bad_fd = io_err.raw_os_error() == Some(EBADF);
      #[cfg(not(unix))]
      let bad_fd = false;
      bad_fd
        || matches!(
          io_err.kind(),
          ErrorKind::BrokenPipe
            | ErrorKind::ConnectionReset
            | ErrorKind::ConnectionAborted
            | ErrorKind::NotConnected
            | ErrorKind::UnexpectedEof
        )
    }
    _ => false,
  }
}

#[inline]
pub(crate) fn is_reliable_link(caps: LinkCaps) -> bool {
  caps.contains(LinkCaps::RELIABLE_STREAM)
}
