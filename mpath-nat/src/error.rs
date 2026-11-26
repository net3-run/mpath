use std::result;

use mpath_codec::Error as CodecError;
use thiserror::Error as ThisError;

/// Failure in STUN, NAT classification, or port-mapping codecs.
#[derive(ThisError, Debug)]
pub enum Error {
  #[error(transparent)]
  Codec(#[from] CodecError),
  #[error("invalid STUN magic cookie")]
  StunMagic,
  #[error("invalid STUN message length")]
  StunLen,
  #[error("STUN fingerprint CRC32 mismatch")]
  StunFingerprint,
  #[error("unsupported STUN message type {0:#06x}")]
  StunMsgType(u16),
  #[error("NAT-PMP returned non-zero status code {0}")]
  NatPmpStatus(u16),
  #[error("malformed UPnP IGD SOAP response")]
  UpnpParse,
}

pub type Result<T> = result::Result<T, Error>;
