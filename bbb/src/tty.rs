#[cfg(unix)]
use std::os::fd::RawFd;
#[cfg(not(unix))]
use std::time::Duration;
#[cfg(windows)]
use std::{io, os::windows::io::AsRawHandle};
use std::{
  io::{IsTerminal, stdin, stdout},
  time::{Duration as StdDuration, Instant, SystemTime},
};

#[cfg(unix)]
use hio::signal::SignalKind;
#[cfg(not(unix))]
use hio::signal::SignalSet;
use hio::{
  chan::{MAsyncTx, mpsc},
  rt::{PlatDriver, current_driver},
  signal::Signal,
  time::sleep as time_sleep,
  tty::{TtyDriver, TtyInfo},
};
#[cfg(unix)]
use libc::{
  F_GETFD, F_GETFL, F_SETFD, F_SETFL, FD_CLOEXEC, O_NONBLOCK, STDIN_FILENO, STDOUT_FILENO, fcntl,
};
#[cfg(windows)]
use windows_sys::Win32::{
  Foundation::HANDLE,
  System::Console::{
    DISABLE_NEWLINE_AUTO_RETURN, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, SetConsoleMode,
  },
};

use crate::Result;

/// How often the suspend detector compares wall-clock and monotonic time.
const RESUME_POLL: StdDuration = StdDuration::from_millis(500);
/// Wall-clock drift beyond this while the monotonic clock barely moved means the machine slept.
const RESUME_GAP: StdDuration = StdDuration::from_millis(700);

/// Marks `fd` non-blocking and close-on-exec.
#[cfg(unix)]
pub(crate) fn set_nonblock_cloexec(fd: RawFd) {
  // SAFETY: `fd` is a valid descriptor; `fcntl` only reads/writes its flags.
  unsafe {
    let flags = fcntl(fd, F_GETFL);
    if flags >= 0 {
      let _ = fcntl(fd, F_SETFL, flags | O_NONBLOCK);
    }
    let fd_flags = fcntl(fd, F_GETFD);
    if fd_flags >= 0 {
      let _ = fcntl(fd, F_SETFD, fd_flags | FD_CLOEXEC);
    }
  }
}

/// Asynchronous local client control signals delivered by the terminal/process signal watcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientSignal {
  Resize(u16, u16),
  Redraw,
  Terminate,
}

/// Guard keeping the local terminal in raw mode (and Windows VT output active) until dropped.
pub struct RawTtyGuard {
  _in_guard: <PlatDriver as TtyDriver>::RawGuard,
  #[cfg(windows)]
  out_orig_mode: Option<(HANDLE, u32)>,
}

impl Drop for RawTtyGuard {
  fn drop(&mut self) {
    #[cfg(windows)]
    if let Some((h, orig)) = self.out_orig_mode {
      // SAFETY: restores original console output mode captured on entry.
      unsafe {
        let _ = SetConsoleMode(h, orig);
      }
    }
  }
}

#[cfg(unix)]
fn stdin_handle() -> <PlatDriver as TtyDriver>::RawHandle {
  STDIN_FILENO
}

#[cfg(unix)]
fn stdout_handle() -> <PlatDriver as TtyDriver>::RawHandle {
  STDOUT_FILENO
}

#[cfg(windows)]
fn stdin_handle() -> <PlatDriver as TtyDriver>::RawHandle {
  io::stdin().as_raw_handle()
}

#[cfg(windows)]
fn stdout_handle() -> <PlatDriver as TtyDriver>::RawHandle {
  io::stdout().as_raw_handle()
}

/// Inspects local stdin terminal status; returns default (`is_tty: false`) outside TTYs.
#[must_use]
pub fn local_tty_info() -> TtyInfo {
  let driver = current_driver();
  let in_info = driver.tty_info(stdin_handle()).unwrap_or_default();
  let out_info = driver.tty_info(stdout_handle()).unwrap_or_default();
  TtyInfo {
    is_tty: in_info.is_tty,
    col: out_info.col.max(in_info.col),
    row: out_info.row.max(in_info.row),
  }
}

/// Non-runtime fallback check whether local standard input refers to an interactive TTY.
#[must_use]
pub fn stdin_is_tty() -> bool {
  stdin().is_terminal()
}

/// Non-runtime check whether local standard output refers to an interactive TTY.
#[must_use]
pub fn stdout_is_tty() -> bool {
  stdout().is_terminal()
}

/// Enters raw mode on local stdin and prepares VT output handling.
pub fn enter_raw_mode() -> Result<RawTtyGuard> {
  let driver = current_driver();
  let in_guard = driver.tty_set_raw(stdin_handle())?;
  #[cfg(windows)]
  let out_orig_mode = enable_win_vt_out(stdout_handle());
  Ok(RawTtyGuard {
    _in_guard: in_guard,
    #[cfg(windows)]
    out_orig_mode,
  })
}

#[cfg(windows)]
fn enable_win_vt_out(h: HANDLE) -> Option<(HANDLE, u32)> {
  let mut orig = 0u32;
  // SAFETY: query and enable VT processing plus bottom-right wrap suppression on valid stdout handle.
  unsafe {
    if GetConsoleMode(h, &raw mut orig) != 0 {
      let _ = SetConsoleMode(
        h,
        orig | ENABLE_VIRTUAL_TERMINAL_PROCESSING | DISABLE_NEWLINE_AUTO_RETURN,
      );
      return Some((h, orig));
    }
  }
  None
}

/// Watches shutdown signals (`SIGTERM`/`SIGHUP`) and, when `watch_resize` is true, terminal size changes.
pub async fn watch_client_signal(tx: MAsyncTx<mpsc::Ring<ClientSignal>>, watch_resize: bool) {
  #[cfg(unix)]
  {
    let base = SignalKind::Terminate.as_set() | SignalKind::Hangup.as_set();
    let set = if watch_resize {
      base | SignalKind::WindowResize.as_set()
    } else {
      base
    };
    let Ok(mut sig) = Signal::open_supported(current_driver(), set) else {
      return;
    };
    while let Ok(kind) = sig.recv().await {
      match kind {
        SignalKind::WindowResize if watch_resize => {
          let info = local_tty_info();
          if info.col > 0
            && info.row > 0
            && tx
              .send(ClientSignal::Resize(info.col, info.row))
              .await
              .is_err()
          {
            break;
          }
        }
        SignalKind::Terminate | SignalKind::Hangup => {
          let _ = tx.send(ClientSignal::Terminate).await;
          break;
        }
        _ => {}
      }
    }
  }
  #[cfg(not(unix))]
  {
    let sig_opt = Signal::open_supported(current_driver(), SignalSet::SHUTDOWN).ok();
    if !watch_resize {
      if let Some(ref sig) = sig_opt
        && sig.recv().await.is_ok()
      {
        let _ = tx.send(ClientSignal::Terminate).await;
      }
      return;
    }
    let mut last = local_tty_info();
    loop {
      if let Some(ref sig) = sig_opt {
        match hio::select(time_sleep(Duration::from_millis(150)), sig.recv()).await {
          hio::Either::Left(()) => {}
          hio::Either::Right(Ok(_)) => {
            let _ = tx.send(ClientSignal::Terminate).await;
            break;
          }
          hio::Either::Right(Err(_)) => break,
        }
      } else {
        time_sleep(Duration::from_millis(150)).await;
      }
      let cur = local_tty_info();
      if (cur.col, cur.row) != (last.col, last.row) {
        // Record the new size before emitting, otherwise every poll re-sends
        // the same `Resize` forever and floods the peer with full repaints.
        last = cur;
        if cur.col > 0
          && cur.row > 0
          && tx
            .send(ClientSignal::Resize(cur.col, cur.row))
            .await
            .is_err()
        {
          break;
        }
      }
    }
  }
}

/// Emits [`ClientSignal::Redraw`] after the machine resumes from sleep.
///
/// The monotonic clock freezes while suspended but the wall clock does not, so a wall-clock jump
/// that the monotonic clock does not share means the terminal was left stale (and the session may
/// have been silent long enough for the peer to drop it). Polling twice a second costs two timer
/// wakes per second and avoids depending on `SIGCONT`, which is not exposed on every platform.
/// A forward wall-clock step (NTP) looks the same and only costs one harmless full repaint.
pub async fn watch_client_resume(tx: MAsyncTx<mpsc::Ring<ClientSignal>>) {
  let mut prev = (SystemTime::now(), Instant::now());
  loop {
    time_sleep(RESUME_POLL).await;
    let cur = (SystemTime::now(), Instant::now());
    let wall = cur.0.duration_since(prev.0).unwrap_or_default();
    let mono = cur.1.saturating_duration_since(prev.1);
    prev = cur;
    if wall.saturating_sub(mono) > RESUME_GAP && tx.send(ClientSignal::Redraw).await.is_err() {
      return;
    }
  }
}
