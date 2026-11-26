use std::result;

use mpath_core::Error as CoreError;
use mpath_ctl::Error as CtlError;
use mpath_link::Error as LinkError;
use mpath_punch::Error as PunchError;
use thiserror::Error as ThisError;

/// Failure inside the deterministic network simulation runtime.
#[derive(ThisError, Debug)]
pub enum Error {
  #[error(transparent)]
  Core(#[from] CoreError),
  #[error(transparent)]
  Ctl(#[from] CtlError),
  #[error(transparent)]
  Link(#[from] LinkError),
  #[error(transparent)]
  Punch(#[from] PunchError),
  #[error("invalid simulated node id {0}")]
  BadNode(usize),
  #[error("simulation execution exceeded step or time limit")]
  Stalled,
}

pub type Result<T> = result::Result<T, Error>;
