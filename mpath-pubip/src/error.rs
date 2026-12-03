use std::{io::Error as IoError, result::Result as StdResult};

use hio::{IoError as HioIoError, tcp::TcpError as HioTcpError};
#[cfg(feature = "doh")]
use mpath_doh::DohError;
use mpath_nat::Error as NatError;
use thiserror::Error;

/// Crate-local error type for public IP discovery, BT DHT probing, and OS network monitoring.
#[derive(Debug, Error)]
pub enum Error {
  #[error("no public IP address discovered")]
  NoPublicIp,
  #[error("no active hio runtime on current thread")]
  NoRuntime,
  #[error("public IP operation timed out")]
  Timeout,
  #[error("OS network change monitor unavailable")]
  NetMonitorUnavailable,
  #[error("malformed bencode payload")]
  Bencode,
  #[error("malformed BitTorrent DHT or tracker payload")]
  DhtProtocol,
  #[cfg(feature = "doh")]
  #[error(transparent)]
  Doh(#[from] DohError),
  #[error(transparent)]
  Nat(#[from] NatError),
  #[error(transparent)]
  Io(#[from] IoError),
  #[error(transparent)]
  HioIo(#[from] HioIoError),
  #[error(transparent)]
  HioTcp(#[from] HioTcpError),
}

pub type Result<T> = StdResult<T, Error>;
