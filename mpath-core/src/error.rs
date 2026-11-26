use std::{io, result};

use getrandom::Error as RandError;
use mpath_codec::Error as CodecError;
use mpath_link::Error as LinkError;
use thiserror::Error as ThisError;

use crate::wire::CloseReason;

/// Failure of a session or connection operation.
#[derive(ThisError, Debug)]
pub enum Error {
  #[error(transparent)]
  Io(#[from] io::Error),
  #[error(transparent)]
  Link(#[from] LinkError),
  #[error(transparent)]
  Codec(#[from] CodecError),
  #[error(transparent)]
  Entropy(#[from] RandError),
  #[error("wire frame is malformed")]
  Frame,
  #[error("wire magic or version mismatch")]
  Version,
  #[error("conversation id mismatch")]
  Conv,
  #[error("handshake failed or timed out")]
  Handshake,
  #[error("stream {0} is gone")]
  StreamGone(u32),
  #[error("no healthy path is available")]
  NoPath,
  #[error("send window is full")]
  WindowFull,
  #[error("operation timed out")]
  Timeout,
  #[error("session is closed: {0:?}")]
  Closed(CloseReason),
}

pub type Result<T> = result::Result<T, Error>;
