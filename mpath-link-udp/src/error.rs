use std::{io, result};

use mpath_link::Error as LinkError;
use thiserror::Error;

/// Failure of a multi-port UDP pool operation.
#[derive(Error, Debug)]
pub enum Error {
  #[error(transparent)]
  Io(#[from] io::Error),
  #[error("pool is closed")]
  Closed,
  #[error("too many ports: max {max}, got {got}")]
  TooManyPort { max: usize, got: usize },
  #[error("port count must be in 1..=64")]
  PortCnt,
  #[error("link kind must be a udp kind (v4, v6 or dual)")]
  Kind,
  #[error("link address has no socket form or mismatches the pool family")]
  Addr,
}

impl Error {
  /// True for the transient "socket buffer is full" condition.
  #[must_use]
  pub fn is_would_block(&self) -> bool {
    matches!(self, Self::Io(err) if err.kind() == io::ErrorKind::WouldBlock)
  }

  /// Converts into the trait-crate error for `LinkFactory` plumbing.
  #[must_use]
  pub fn into_link(self) -> LinkError {
    self.into()
  }
}

impl From<Error> for LinkError {
  fn from(err: Error) -> Self {
    match err {
      Error::Io(e) => Self::Io(e),
      Error::Closed => Self::Closed,
      Error::TooManyPort { .. } | Error::PortCnt | Error::Kind => Self::Config,
      Error::Addr => Self::Addr,
    }
  }
}

pub type Result<T> = result::Result<T, Error>;
