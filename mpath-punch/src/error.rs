use std::result;

use mpath_codec::Error as CodecError;
use mpath_ctl::Error as CtlError;
use mpath_link::Error as LinkError;
use thiserror::Error as ThisError;

use crate::policy::PunchMethod;

/// Failure during hole-punching coordination or execution.
#[derive(ThisError, Debug)]
pub enum Error {
  #[error(transparent)]
  Codec(#[from] CodecError),
  #[error(transparent)]
  Ctl(#[from] CtlError),
  #[error(transparent)]
  Link(#[from] LinkError),
  #[error("invalid punch packet magic or version")]
  PacketMagic,
  #[error("punch packet checksum mismatch")]
  PacketChecksum,
  #[error("peer is currently blacklisted")]
  Blacklisted,
  #[error("peer punch backoff window has not elapsed")]
  BackoffActive,
  #[error("unsupported or unpunchable NAT pair method {0:?}")]
  UnsupportedMethod(PunchMethod),
  #[error("no usable candidate address provided")]
  NoCandidate,
  #[error("punch attempt timed out")]
  Timeout,
  #[error("simultaneous open glare yielded to remote peer")]
  GlareYielded,
}

pub type Result<T> = result::Result<T, Error>;
