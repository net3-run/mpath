use std::{io, net::AddrParseError, path::PathBuf, result};

use autozstd::Error as AutozstdError;
use getrandom::Error as RandError;
use ignore::Error as IgnoreError;
use mpath_boot::Error as BootError;
use mpath_codec::Error as CodecError;
use mpath_core::Error as MpError;
use mpath_ctl::Error as CtlError;
use mpath_qio::TcpError;
#[cfg(feature = "cli")]
use mpath_ssh::Error as SshError;
use thiserror::Error as ThisError;

/// Process exit code on success.
pub const EXIT_OK: i32 = 0;

/// Errors produced by the `msync` engine and CLI runner.
#[derive(ThisError, Debug)]
pub enum Error {
  #[error(transparent)]
  Io(#[from] io::Error),

  #[error(transparent)]
  Codec(#[from] CodecError),

  #[error(transparent)]
  Mp(#[from] MpError),

  #[error(transparent)]
  Ctl(#[from] CtlError),

  #[error(transparent)]
  Tcp(#[from] TcpError),

  #[error(transparent)]
  Boot(#[from] BootError),

  #[cfg(feature = "cli")]
  #[error(transparent)]
  Ssh(#[from] SshError),

  #[error(transparent)]
  Autozstd(#[from] AutozstdError),

  #[error(transparent)]
  Ignore(#[from] IgnoreError),

  #[error(transparent)]
  Entropy(#[from] RandError),

  #[error(transparent)]
  AddrParse(#[from] AddrParseError),

  #[error("authentication failed")]
  Auth,

  #[error("permission denied: {0}")]
  Permission(String),

  #[error("seeding denied by policy")]
  SeedDenied,

  #[error("invalid protocol frame")]
  Protocol,

  #[error("trailing bytes after decoded frame")]
  TrailingBytes,

  #[error("invalid path component")]
  PathComponent,

  #[error("path exceeds max depth {0}")]
  PathDepth(usize),

  #[error("path exceeds max length {0}")]
  PathLen(usize),

  #[error("invalid reconciliation range bounds")]
  RangeOrder,

  #[error("unsupported protocol version: {0}")]
  Version(u16),

  #[error("digest mismatch")]
  DigestMismatch,

  #[error("unexpected end of stream")]
  UnexpectedEof,

  #[error("internal pipeline channel closed")]
  ChannelClosed,

  #[error("path escapes sync root")]
  PathEscape,

  #[error("entry not found: {0}")]
  NotFound(String),

  #[error("operation timed out")]
  Timeout,

  #[error(
    "transfer stalled after {idle_secs}s with no incremental data (transferred {transferred_bytes} bytes)"
  )]
  Stalled {
    idle_secs: u64,
    transferred_bytes: u64,
  },

  #[error("pack batch overflow")]
  PackBatchOverflow,

  #[error("pack need entry is no longer small: {0}")]
  PackNeedStale(String),

  #[error("invalid argument: {0}")]
  InvalidArg(String),

  #[error("missing source/destination or subcommand; run --help for usage")]
  MissingSubcommand,

  #[error("secret file is empty: {0}")]
  EmptySecret(PathBuf),

  #[error(
    "no shared secret configured; pass --secret, --secret-file, or --insecure-dev-secret for local testing"
  )]
  MissingSecret,

  #[error("another msync writer holds the state lock: {0}")]
  StateLocked(PathBuf),

  #[error(
    "remote host '{host}' does not have `{bin}` installed ({stderr}); install `{bin}` on '{host}' or pass --remote-bin <PATH>"
  )]
  RemoteBinMissing {
    bin: String,
    host: String,
    stderr: String,
  },
}

impl Error {
  /// Maps an error to a deterministic process exit code.
  #[must_use]
  pub const fn exit_code(&self) -> i32 {
    match self {
      Self::MissingSubcommand
      | Self::InvalidArg(_)
      | Self::AddrParse(_)
      | Self::PathComponent
      | Self::PathDepth(_)
      | Self::PathLen(_)
      | Self::EmptySecret(_)
      | Self::MissingSecret => 2,
      Self::Auth | Self::Permission(_) | Self::SeedDenied => 3,
      #[cfg(feature = "cli")]
      Self::Ssh(SshError::AuthFailed | SshError::HostKeyMismatch { .. }) => 3,
      Self::Timeout | Self::Stalled { .. } => 4,
      #[cfg(feature = "cli")]
      Self::Ssh(SshError::Timeout) => 4,
      Self::RemoteBinMissing { .. } => 127,
      #[cfg(feature = "cli")]
      Self::Ssh(SshError::RemoteCommandNotFound { .. }) => 127,
      _ => 1,
    }
  }
}

impl From<qio::IoError> for Error {
  fn from(err: qio::IoError) -> Self {
    Self::Io(io::Error::from(err))
  }
}

pub type Result<T> = result::Result<T, Error>;
