use std::{ffi::NulError, io, result};

use bbb_term::Error as TermError;
use getrandom::Error as RandomError;
use hio::{IoError as HioIoError, signal::SignalError};
use mpath_boot::Error as BootError;
use mpath_codec::Error as CodecError;
use mpath_core::Error as CoreError;
use mpath_ctl::Error as CtlError;
use mpath_hio::TcpError;
use mpath_obfs::Error as ObfsError;
use mpath_punch::Error as PunchError;
use mpath_ssh::Error as SshError;
use thiserror::Error as ThisError;

/// Failure in local PTY/Exec spawning, terminal setup, daemon IPC, or session transport.
#[derive(ThisError, Debug)]
pub enum Error {
  #[error(transparent)]
  Io(#[from] io::Error),
  #[error(transparent)]
  Nul(#[from] NulError),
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
  #[error("getrandom failed: {0}")]
  Random(#[from] RandomError),
  #[error("CreatePseudoConsole failed: 0x{0:08x}")]
  PseudoConsole(i32),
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
  #[error("write queue is full")]
  Backpressure,
  #[error("operation timed out")]
  Timeout,
}

impl From<HioIoError> for Error {
  fn from(err: HioIoError) -> Self {
    Self::Io(io::Error::from(err))
  }
}

pub type Result<T> = result::Result<T, Error>;
