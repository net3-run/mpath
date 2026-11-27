use std::{io::Error as IoError, result::Result as StdResult};

use mpath_doh::DohError;
use mpath_nat::Error as NatError;
use qio::IoError as QioIoError;
use qio::tcp::TcpError as QioTcpError;
use thiserror::Error;

/// Crate-local error type for public IP discovery, BT DHT probing, and OS network monitoring.
#[derive(Debug, Error)]
pub enum Error {
  #[error("no public IP address discovered")]
  NoPublicIp,
  #[error("no active qio runtime on current thread")]
  NoRuntime,
  #[error("public IP operation timed out")]
  Timeout,
  #[error("OS network change monitor unavailable")]
  NetMonitorUnavailable,
  #[error("malformed bencode payload")]
  Bencode,
  #[error("malformed BitTorrent DHT or tracker payload")]
  DhtProtocol,
  #[error("operation cancelled")]
  Cancelled,
  #[error(transparent)]
  Doh(#[from] DohError),
  #[error(transparent)]
  Nat(#[from] NatError),
  #[error(transparent)]
  Io(#[from] IoError),
  #[error(transparent)]
  QioIo(#[from] QioIoError),
  #[error(transparent)]
  QioTcp(#[from] QioTcpError),
}

pub type Result<T> = StdResult<T, Error>;
