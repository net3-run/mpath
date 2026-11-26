use std::{io::Error as IoError, result::Result as StdResult};

use mpath_codec::Error as CodecError;
use mpath_ctl::Error as CtlError;
use qio::{IoError as QioIoError, dns::DnsError, tcp::TcpError, uds::UdsError};
use ssh_encoding::Error as SshEncodingError;
use ssh_key::Error as KeyError;
use thiserror::Error as ThisError;

/// Failure returned by the pure-Rust `qio` SSHv2 client and control channel.
#[derive(ThisError, Debug)]
pub enum Error {
  #[error("io error: {0}")]
  Io(#[from] IoError),
  #[error("ssh protocol error: {0}")]
  Protocol(String),
  #[error("ssh cryptographic verification failed: {0}")]
  Crypto(&'static str),
  #[error("ssh authentication failed")]
  AuthFailed,
  #[error("remote host key mismatch for {host} ({actual})")]
  HostKeyMismatch { host: String, actual: String },
  #[error("unknown host key for {host} ({fingerprint}) under strict host key checking")]
  HostKeyUnknown { host: String, fingerprint: String },
  #[error("ssh channel open rejected ({code}): {desc}")]
  ChannelRejected { code: u32, desc: String },
  #[error("remote command '{cmd}' not found (exit 127): {stderr}")]
  RemoteCommandNotFound { cmd: String, stderr: String },
  #[error("remote ssh command exited with status {code}: {stderr}")]
  RemoteExit { code: u32, stderr: String },
  #[error("control codec error: {0}")]
  Codec(#[from] CodecError),
  #[error("ssh key error: {0}")]
  Key(#[from] KeyError),
  #[error("ssh encoding error: {0}")]
  SshEncoding(#[from] SshEncodingError),
  #[error("ssh config error: {0}")]
  Config(String),
  #[error("ssh connection closed")]
  Closed,
  #[error("ssh operation timed out")]
  Timeout,
}

pub type Result<T> = StdResult<T, Error>;

impl From<QioIoError> for Error {
  fn from(err: QioIoError) -> Self {
    Self::Io(err.into())
  }
}

impl From<TcpError> for Error {
  fn from(err: TcpError) -> Self {
    Self::Io(err.into())
  }
}

impl From<UdsError> for Error {
  fn from(err: UdsError) -> Self {
    Self::Io(err.into())
  }
}

impl From<DnsError> for Error {
  fn from(err: DnsError) -> Self {
    Self::Io(err.into())
  }
}

pub(crate) fn to_ctl_err(err: Error) -> CtlError {
  match err {
    Error::Io(e) => CtlError::Io(e),
    Error::Codec(e) => CtlError::Codec(e),
    Error::Closed => CtlError::Closed,
    Error::Timeout => CtlError::Timeout,
    other => CtlError::Custom(Box::new(other)),
  }
}
