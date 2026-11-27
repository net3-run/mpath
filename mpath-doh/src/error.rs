use std::{io::Error as IoError, result::Result as StdResult};

use qio::{dns::DnsError, req::ReqError};
use thiserror::Error;

/// Crate-local error type for RFC 8484 DoH encoding, racing, and filtering.
#[derive(Debug, Error)]
pub enum DohError {
  #[error("invalid DNS name")]
  InvalidName,
  #[error("malformed DNS wire message")]
  MalformedWire,
  #[error("DNS pointer loop detected")]
  PointerLoop,
  #[error("unexpected HTTP status {0}")]
  HttpStatus(u16),
  #[error("empty DNS answer")]
  EmptyAnswer,
  #[error("DNS answer filtered as poisoned or non-routable")]
  PoisonedAnswer,
  #[error("DNS NXDOMAIN")]
  NxDomain,
  #[error("DNS server failure rcode {0}")]
  ServerFail(u8),
  #[error("all DoH upstream attempts failed")]
  AllFailed,
  #[error("DoH resolution timed out")]
  Timeout,
  #[error("no active qio runtime driver on current thread")]
  NoRuntime,
  #[error(transparent)]
  Dns(#[from] DnsError),
  #[error(transparent)]
  Req(#[from] ReqError),
  #[error(transparent)]
  Io(#[from] IoError),
}

impl DohError {
  pub(crate) fn from_dns(err: DnsError) -> Self {
    match err {
      DnsError::InvalidName => Self::InvalidName,
      DnsError::PointerLoop => Self::PointerLoop,
      DnsError::NxDomain => Self::NxDomain,
      DnsError::MalformedPkt => Self::MalformedWire,
      DnsError::ServerFail => Self::ServerFail(2),
      other => Self::Dns(other),
    }
  }
}

pub type Result<T> = StdResult<T, DohError>;
