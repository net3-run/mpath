use std::io::{IsTerminal, stdin, stdout};
#[cfg(not(unix))]
use std::time::Duration;
#[cfg(windows)]
use std::{io, os::windows::io::AsRawHandle};

#[cfg(unix)]
use libc::{STDIN_FILENO, STDOUT_FILENO};
#[cfg(unix)]
use qio::signal::Signal;
#[cfg(not(unix))]
use qio::time::sleep;
use qio::{
  chan::{MAsyncTx, mpsc},
  rt::{PlatDriver, current_driver},
  tty::{TtyDriver, TtyInfo},
};
#[cfg(unix)]
use qio_trait::SignalKind;
#[cfg(windows)]
use windows_sys::Win32::{
  Foundation::HANDLE,
  System::Console::{
    DISABLE_NEWLINE_AUTO_RETURN, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, SetConsoleMode,
  },
};

use crate::Result;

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

/// Watches terminal resize events and forwards `(col_cnt, row_cnt)` to `tx`.
pub async fn watch_window_resize(tx: MAsyncTx<mpsc::Ring<(u16, u16)>>) {
  #[cfg(unix)]
  {
    let Ok(sig) = Signal::open(current_driver(), SignalKind::WindowResize.as_set()) else {
      return;
    };
    while let Ok(_kind) = sig.recv().await {
      let info = local_tty_info();
      if info.col > 0 && info.row > 0 && tx.send((info.col, info.row)).await.is_err() {
        break;
      }
    }
  }
  #[cfg(not(unix))]
  {
    let mut last = local_tty_info();
    loop {
      sleep(Duration::from_millis(150)).await;
      let cur = local_tty_info();
      if (cur.col, cur.row) != (last.col, last.row) && cur.col > 0 && cur.row > 0 {
        last = cur;
        if tx.send((cur.col, cur.row)).await.is_err() {
          break;
        }
      }
    }
  }
}
