#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod win;

use bytes::Bytes;
#[cfg(unix)]
use unix as imp;
#[cfg(windows)]
use win as imp;

use crate::Result;

/// Event produced asynchronously by a spawned local PTY session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PtyEvent {
  Output(Bytes),
  Exit(i32),
}

/// Configuration for spawning an interactive shell or command inside a PTY.
#[derive(Clone, Debug)]
pub struct PtySpec<'a> {
  pub col_cnt: u16,
  pub row_cnt: u16,
  pub term: &'a str,
  pub cmd_li: &'a [String],
}

/// Shared cross-session PTY event multiplexer (1 shared poll loop on Unix).
pub struct PtyReactor {
  inner: imp::ImpReactor,
}

impl PtyReactor {
  /// Starts the PTY reactor.
  pub fn new() -> Result<Self> {
    Ok(Self {
      inner: imp::ImpReactor::new()?,
    })
  }

  /// Spawns one child process bound to a fresh pseudo-terminal.
  pub fn spawn(&self, spec: &PtySpec<'_>) -> Result<PtySession> {
    Ok(PtySession {
      inner: self.inner.spawn(spec)?,
    })
  }
}

/// Handle owning one live pseudo-terminal child process.
pub struct PtySession {
  inner: imp::ImpSession,
}

impl PtySession {
  /// Writes keyboard / stdin bytes to the child PTY.
  pub fn write(&mut self, data: &[u8]) -> Result<()> {
    self.inner.write(data)
  }

  /// Updates the PTY window dimensions and notifies the child process group (`SIGWINCH`).
  pub fn resize(&mut self, col_cnt: u16, row_cnt: u16) -> Result<()> {
    self.inner.resize(col_cnt, row_cnt)
  }

  /// Receives next PTY output chunk or child exit notification.
  pub async fn recv(&self) -> Option<PtyEvent> {
    self.inner.recv().await
  }

  /// Non-blocking receive of queued PTY events.
  pub fn try_recv(&self) -> Option<PtyEvent> {
    self.inner.try_recv()
  }

  /// Force-terminates the PTY child process if still running.
  pub fn terminate(&mut self) {
    self.inner.terminate();
  }
}
