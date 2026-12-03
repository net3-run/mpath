use std::{error::Error as StdError, io, result};

use mpath_codec::Error as CodecError;
use thiserror::Error as ThisError;

/// Failure on a control-plane bootstrap or channel operation.
#[derive(ThisError, Debug)]
pub enum Error {
  #[error(transparent)]
  Codec(#[from] CodecError),
  #[error(transparent)]
  Io(#[from] io::Error),
  #[error(transparent)]
  Custom(#[from] Box<dyn StdError + Send + Sync>),
  #[error("control channel closed")]
  Closed,
  #[error("endpoint or payload exceeds maximum length")]
  TooLarge,
  #[error("unexpected control message kind: expected {expected:#06x}, got {got:#06x}")]
  UnexpectedKind { expected: u16, got: u16 },
  #[error("control operation timed out")]
  Timeout,
}

pub type Result<T> = result::Result<T, Error>;
