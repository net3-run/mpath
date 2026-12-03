use std::result;

use thiserror::Error;

#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum Error {
  #[error("input truncated")]
  Truncated,
  #[error("trailing bytes after decoded value")]
  Trailing,
  #[error("output buffer too small")]
  BufferFull,
  #[error("varint exceeds 64 bits")]
  VarintOverflow,
  #[error("varint is not minimally encoded")]
  VarintNotMinimal,
  #[error("invalid boolean byte")]
  Bool,
  #[error("unknown or reserved enum discriminant")]
  Enum,
  #[error("invalid utf-8")]
  Utf8,
}

pub type Result<T> = result::Result<T, Error>;
