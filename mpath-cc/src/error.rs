use std::result;

use mpath_codec::Error as CodecError;
use thiserror::Error;

#[derive(Error, Debug)]
pub enum Error {
  #[error(transparent)]
  Codec(#[from] CodecError),
}

pub type Result<T> = result::Result<T, Error>;
