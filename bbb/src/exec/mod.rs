//! Non-interactive one-shot child runner (`ssh host cmd` style) with separate
//! stdout/stderr and bounded stdin backpressure.
//!
//! Platform transports live in `unix.rs` (pipe fds + `hio` fd watches) and
//! `win.rs` (blocking helper threads), while this module owns the shared event
//! type, the session struct and the spawn dispatch.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod win;

#[cfg(windows)]
use std::sync::mpsc::Sender;
#[cfg(unix)]
use std::{cell::Cell, rc::Rc};

use bytes::Bytes;
use hio::{
  chan::{AsyncRx, mpsc},
  sync::Mutex,
};

use crate::Result;

const EVT_CAP: usize = 256;
const READ_CHUNK: usize = 16 * 1024;
/// Hard cap for stdin queued behind a child that is not reading; beyond this the caller sees
/// backpressure instead of the daemon growing without bound.
pub(crate) const MAX_STDIN_QUEUE_BYTE: usize = 4 * 1024 * 1024;

/// Event produced asynchronously by a spawned non-interactive child command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecEvent {
  Stdout(Bytes),
  Stderr(Bytes),
  Exit(i32),
}

/// Non-interactive one-shot child runner (`ssh host cmd` style) with separate stdout/stderr.
pub struct ExecSession {
  pid: u32,
  #[cfg(unix)]
  stdin: Rc<unix::ExecStdinShared>,
  #[cfg(unix)]
  child_done: Rc<Cell<bool>>,
  #[cfg(windows)]
  in_tx: Option<Sender<win::StdinCmd>>,
  rx: Mutex<AsyncRx<mpsc::Ring<ExecEvent>>>,
  closed: bool,
}

impl ExecSession {
  /// Spawns `cmd_li` via the local platform shell using piped stdin/stdout/stderr.
  pub fn spawn(cmd_li: &[String]) -> Result<Self> {
    #[cfg(unix)]
    {
      Self::spawn_unix(cmd_li)
    }
    #[cfg(windows)]
    {
      Self::spawn_win(cmd_li)
    }
  }

  /// Receives next stdout, stderr, or exit event.
  pub async fn recv(&self) -> Option<ExecEvent> {
    self.rx.lock().await.recv().await.ok()
  }
}

impl Drop for ExecSession {
  fn drop(&mut self) {
    self.close_stdin();
  }
}
