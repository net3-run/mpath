use std::{io, result};

use thiserror::Error;

/// Failure of a datagram link operation.
///
/// `Io` carries the raw OS error, so the non-blocking `WouldBlock` semantic is
/// expressed as `Error::Io(err)` with `err.kind() == ErrorKind::WouldBlock`.
#[derive(Error, Debug)]
pub enum Error {
  #[error(transparent)]
  Io(#[from] io::Error),
  #[error("link is closed")]
  Closed,
  #[error("operation requires a capability the link does not support")]
  Unsupported,
  #[error("link address has no socket form or mismatches the link")]
  Addr,
  #[error("gso segment length must be non-zero and within the link mtu")]
  SegLen,
  #[error("datagram exceeds the link limit: max {max}, got {got}")]
  MsgTooLarge { max: usize, got: usize },
  #[error("invalid link configuration")]
  Config,
  #[error("packet nonce space exhausted; rekey or rotate the path")]
  NonceExhausted,
}

impl Error {
  /// True for the transient "queue is full, retry later" condition.
  #[must_use]
  pub fn is_would_block(&self) -> bool {
    matches!(self, Self::Io(err) if err.kind() == io::ErrorKind::WouldBlock)
  }
}

/// Alias used by the trait signatures in the interface design.
pub type LinkError = Error;

pub type Result<T> = result::Result<T, Error>;
