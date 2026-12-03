use std::result;

use mpath_codec::Error as CodecError;
use thiserror::Error as ThisError;

/// Failure in multiplexed relay framing or forwarding.
#[derive(ThisError, Debug)]
pub enum Error {
  #[error(transparent)]
  Codec(#[from] CodecError),
  #[error("truncated or malformed ChannelData header")]
  Frame,
}

pub type Result<T> = result::Result<T, Error>;
