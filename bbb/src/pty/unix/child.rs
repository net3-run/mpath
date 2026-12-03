//! Unix PTY allocation and child `execve` setup.

#[cfg(not(target_os = "linux"))]
use std::ffi::CStr;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::mem::zeroed;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
use std::{
  env,
  ffi::{CString, OsStr},
  io::Error as IoError,
  os::fd::RawFd,
  path::Path,
  ptr,
};

#[cfg(target_os = "linux")]
use libc::TIOCGPTN;
#[cfg(target_os = "macos")]
use libc::TIOCPTYGNAME;
#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
use libc::ptsname;
use libc::{
  _exit, O_NOCTTY, O_RDWR, TIOCSCTTY, TIOCSWINSZ, c_char, c_int, close, dup2, execve, fork,
  grantpt, ioctl, posix_openpt, setsid, unlockpt, winsize,
};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use libc::{IUTF8, TCSANOW, tcgetattr, tcsetattr, termios};

use crate::{Error, Result, pty::PtySpec, tty::set_nonblock_cloexec};

pub(super) fn open_pty_pair() -> Result<(RawFd, CString)> {
  // SAFETY: POSIX pseudo-terminal master allocation.
  let master = unsafe { posix_openpt(O_RDWR | O_NOCTTY) };
  if master < 0 {
    return Err(Error::Io(IoError::last_os_error()));
  }
  // SAFETY: `master` is valid; grant permissions and unlock slave before path lookup.
  if unsafe { grantpt(master) } < 0 || unsafe { unlockpt(master) } < 0 {
    let err = IoError::last_os_error();
    // SAFETY: cleaning up failed master PTY descriptor.
    unsafe { close(master) };
    return Err(Error::Io(err));
  }
  set_nonblock_cloexec(master);
  let slave_path = match slave_pts_path(master) {
    Ok(p) => p,
    Err(err) => {
      // SAFETY: cleaning up failed master PTY descriptor.
      unsafe { close(master) };
      return Err(err);
    }
  };
  Ok((master, slave_path))
}

#[cfg(target_os = "linux")]
fn slave_pts_path(master: RawFd) -> Result<CString> {
  let mut ptn: c_int = 0;
  // SAFETY: `TIOCGPTN` writes the integer slave pty index on Linux.
  if unsafe { ioctl(master, TIOCGPTN, &raw mut ptn) } < 0 {
    return Err(Error::Io(IoError::last_os_error()));
  }
  CString::new(format!("/dev/pts/{ptn}")).map_err(Error::from)
}

#[cfg(target_os = "macos")]
fn slave_pts_path(master: RawFd) -> Result<CString> {
  let mut buf = [0 as c_char; 128];
  // SAFETY: `TIOCPTYGNAME` writes NUL-terminated slave device path into 128-byte buffer on macOS.
  if unsafe { ioctl(master, TIOCPTYGNAME as _, buf.as_mut_ptr()) } < 0 {
    return Err(Error::Io(IoError::last_os_error()));
  }
  // SAFETY: the ioctl above guarantees `buf` holds a NUL-terminated path.
  let cstr = unsafe { CStr::from_ptr(buf.as_ptr()) };
  Ok(cstr.to_owned())
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
fn slave_pts_path(master: RawFd) -> Result<CString> {
  // SAFETY: fallback POSIX ptsname.
  let ptr = unsafe { ptsname(master) };
  if ptr.is_null() {
    return Err(Error::Io(IoError::last_os_error()));
  }
  Ok(unsafe { CStr::from_ptr(ptr) }.to_owned())
}

/// Builds one `KEY=VALUE` environment entry from raw bytes without assuming UTF-8.
fn env_entry(key: &OsStr, val: &OsStr) -> Option<CString> {
  let mut raw = Vec::with_capacity(key.len() + val.len() + 1);
  raw.extend_from_slice(key.as_bytes());
  raw.push(b'=');
  raw.extend_from_slice(val.as_bytes());
  CString::new(raw).ok()
}

fn resolve_exec_path(bin: &str) -> String {
  if bin.contains('/') || Path::new(bin).is_absolute() {
    return bin.to_string();
  }
  if let Some(path_var) = env::var_os("PATH") {
    for dir in env::split_paths(&path_var) {
      let cand = dir.join(bin);
      if cand.is_file() {
        return cand.to_string_lossy().into_owned();
      }
    }
  }
  bin.to_string()
}

pub(super) fn spawn_pty_child(
  master_fd: RawFd,
  slave_path: &CString,
  spec: &PtySpec<'_>,
) -> Result<c_int> {
  let shell = env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
  let exec_path = resolve_exec_path(&shell);
  let exec_c = CString::new(exec_path.as_str())?;
  let shell_c = CString::new(shell.as_str())?;

  // Pre-build child environment before `fork` so the child only invokes async-signal-safe `execve`.
  // `env::vars()` panics on non-UTF-8 values, which are legal on Unix; forward raw bytes instead.
  let mut env_c_li: Vec<CString> = env::vars_os()
    .filter(|(k, _)| {
      k.as_os_str() != OsStr::new("TERM") && k.as_os_str() != OsStr::new("COLORTERM")
    })
    .filter_map(|(k, v)| env_entry(&k, &v))
    .collect();
  env_c_li.push(CString::new(format!("TERM={}", spec.term))?);
  env_c_li.push(CString::new("COLORTERM=truecolor")?);
  let mut envp_ptr_li: Vec<*const c_char> = env_c_li.iter().map(|c| c.as_ptr()).collect();
  envp_ptr_li.push(ptr::null());

  let mut arg_c_li: Vec<CString> = Vec::new();
  if spec.cmd_li.is_empty() {
    let base = shell
      .rsplit('/')
      .next()
      .filter(|s| !s.is_empty())
      .unwrap_or("sh");
    let login_argv0 = CString::new(format!("-{base}"))?;
    arg_c_li.push(login_argv0);
  } else {
    arg_c_li.push(shell_c);
    arg_c_li.push(CString::new("-c")?);
    let joined = spec.cmd_li.join(" ");
    arg_c_li.push(CString::new(joined)?);
  }
  let mut argv_ptr_li: Vec<*const c_char> = arg_c_li.iter().map(|c| c.as_ptr()).collect();
  argv_ptr_li.push(ptr::null());

  let ws = winsize {
    ws_row: spec.row_cnt.max(1),
    ws_col: spec.col_cnt.max(1),
    ws_xpixel: 0,
    ws_ypixel: 0,
  };

  // SAFETY: all CStrings and pointer arrays are pre-built prior to `fork`, so only async-signal-safe calls run in the child.
  let pid = unsafe { fork() };
  if pid < 0 {
    return Err(Error::Io(IoError::last_os_error()));
  }
  if pid == 0 {
    // SAFETY: child process setup using strictly async-signal-safe syscalls after `fork()`.
    unsafe {
      let _ = close(master_fd);
      if setsid() < 0 {
        _exit(126);
      }
      let slave_fd = libc::open(slave_path.as_ptr(), O_RDWR);
      if slave_fd < 0 {
        _exit(126);
      }
      let _ = ioctl(slave_fd, TIOCSCTTY as _, 0 as c_int);
      let _ = ioctl(slave_fd, TIOCSWINSZ, &raw const ws);
      #[cfg(any(target_os = "linux", target_os = "macos"))]
      {
        let mut tio: termios = zeroed();
        if tcgetattr(slave_fd, &raw mut tio) == 0 {
          tio.c_iflag |= IUTF8;
          let _ = tcsetattr(slave_fd, TCSANOW, &raw const tio);
        }
      }
      let _ = dup2(slave_fd, 0);
      let _ = dup2(slave_fd, 1);
      let _ = dup2(slave_fd, 2);
      if slave_fd > 2 {
        let _ = close(slave_fd);
      }
      let _ = execve(exec_c.as_ptr(), argv_ptr_li.as_ptr(), envp_ptr_li.as_ptr());
      _exit(127);
    }
  }
  Ok(pid)
}
