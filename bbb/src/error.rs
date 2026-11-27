use std::{io, result};

use bbb_term::Error as TermError;
use mpath_boot::Error as BootError;
use mpath_codec::Error as CodecError;
use mpath_core::Error as CoreError;
use mpath_ctl::Error as CtlError;
use mpath_obfs::Error as ObfsError;
use mpath_punch::Error as PunchError;
use mpath_qio::TcpError;
use mpath_ssh::Error as SshError;
use qio::{IoError as QioIoError, signal::SignalError};
use thiserror::Error as ThisError;

/// Failure in local PTY/Exec spawning, terminal setup, daemon IPC, or session transport.
#[derive(ThisError, Debug)]
pub enum Error {
  #[error(transparent)]
  Io(#[from] io::Error),
  #[error(transparent)]
  Codec(#[from] CodecError),
  #[error(transparent)]
  Core(#[from] CoreError),
  #[error(transparent)]
  Boot(#[from] BootError),
  #[error(transparent)]
  Ctl(#[from] CtlError),
  #[error(transparent)]
  Obfs(#[from] ObfsError),
  #[error(transparent)]
  Punch(#[from] PunchError),
  #[error(transparent)]
  Tcp(#[from] TcpError),
  #[error(transparent)]
  Ssh(#[from] SshError),
  #[error(transparent)]
  Term(#[from] TermError),
  #[error(transparent)]
  Signal(#[from] SignalError),
  #[error("pty error: {0}")]
  Pty(String),
  #[error("ipc error: {0}")]
  Ipc(String),
  #[error("cli error: {0}")]
  Cli(String),
  #[error("remote bootstrap error: {0}")]
  Remote(String),
  #[error(
    "bbb bootstrap protocol mismatch: peer v{peer_ver}, local v{local_ver}; reinstall bbb on \
           both sides"
  )]
  ProtoMismatch { peer_ver: u64, local_ver: u64 },
  #[error("session closed")]
  Closed,
  #[error("operation timed out")]
  Timeout,
}

impl From<QioIoError> for Error {
  fn from(err: QioIoError) -> Self {
    Self::Io(io::Error::from(err))
  }
}

pub type Result<T> = result::Result<T, Error>;
