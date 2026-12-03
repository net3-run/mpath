use std::{io, result};

use mpath_codec::Error as CodecError;
use mpath_core::Error as CoreError;
use mpath_ctl::Error as CtlError;
use mpath_hio::TcpError;
use mpath_obfs::Error as ObfsError;
use mpath_punch::Error as PunchError;
use thiserror::Error as ThisError;

/// Failure during multipath bootstrap, STUN discovery, NAT traversal, or TCP fallback.
#[derive(ThisError, Debug)]
pub enum Error {
  #[error(transparent)]
  Io(#[from] io::Error),
  #[error(transparent)]
  Core(#[from] CoreError),
  #[error(transparent)]
  Codec(#[from] CodecError),
  #[error(transparent)]
  Ctl(#[from] CtlError),
  #[error(transparent)]
  Punch(#[from] PunchError),
  #[error(transparent)]
  Tcp(#[from] TcpError),
  #[error(transparent)]
  Obfs(#[from] ObfsError),
  #[error("bootstrap operation timed out")]
  Timeout,
  #[error("bootstrap protocol error")]
  Protocol,
  #[error("bootstrap channel closed")]
  ChannelClosed,
  #[error("bootstrap token authentication failed")]
  Auth,
}

pub type Result<T> = result::Result<T, Error>;

impl From<hio::IoError> for Error {
  fn from(err: hio::IoError) -> Self {
    Self::Io(io::Error::from(err))
  }
}
