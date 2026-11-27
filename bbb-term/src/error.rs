use std::result::Result as StdResult;

use autozstd::Error as ZstdError;
use mpath_codec::Error as CodecError;
use thiserror::Error as ThisError;

/// Errors returned by `bbb-term` state synchronization and diff decoding.
#[derive(ThisError, Debug)]
pub enum Error {
  #[error(transparent)]
  Codec(#[from] CodecError),
  #[error(transparent)]
  Compress(#[from] ZstdError),
  #[error("invalid terminal screen dimensions")]
  InvalidScreen,
  #[error("invalid state sync frame")]
  InvalidFrame,
}

pub type Result<T> = StdResult<T, Error>;
