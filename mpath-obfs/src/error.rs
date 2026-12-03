use std::result::Result as StdResult;

use mpath_link::Error as LinkError;
use thiserror::Error as ThisError;

/// Errors returned by `mpath-obfs` framing, verification, and link wrapping.
#[derive(ThisError, Debug)]
pub enum Error {
  #[error("packet shorter than obfuscation header")]
  Truncated,
  #[error("unknown or mismatched session id")]
  BadSession,
  #[error("integrity tag mismatch")]
  BadTag,
  #[error("replayed or expired packet counter")]
  Replay,
  #[error("buffer too small for obfuscated frame")]
  BufferTooSmall,
  #[error(transparent)]
  Link(#[from] LinkError),
}

pub type Result<T> = StdResult<T, Error>;
