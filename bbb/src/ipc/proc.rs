//! Daemon process discovery, identity verification and TOCTOU-free signalling.
//!
//! Recorded pid files are only advisory: a pid can be recycled between the read
//! and the signal. Linux therefore pins the process behind a `pidfd` before
//! inspecting `/proc/{pid}` and delivers every signal through it, while other
//! Unix targets re-verify the command line immediately before each signal off
//! the reactor thread.

#[cfg(all(unix, not(target_os = "linux")))]
use std::process::Command;
#[cfg(target_os = "linux")]
use std::{
  fs,
  os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
  ptr::null_mut,
};
#[cfg(unix)]
use std::{io::Error as IoError, path::PathBuf, process};
use std::{
  path::Path,
  time::{Duration, Instant},
};

#[cfg(unix)]
use hio::spawn_blocking;
use hio::time::sleep;
#[cfg(windows)]
use windows_sys::Win32::{
  Foundation::CloseHandle,
  System::Threading::{
    GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    TerminateProcess,
  },
};

use super::{
  IpcReq, IpcResp, PingProbe, probe_daemon, purge_daemon_file, read_daemon_pid, recv_ipc, send_ipc,
};
use crate::{Error, Result};

/// Grace period between SIGTERM and SIGKILL when stopping a daemon.
const TERM_GRACE: Duration = Duration::from_millis(1500);
/// Grace period after SIGKILL before `--restart` reports failure.
const KILL_GRACE: Duration = Duration::from_secs(2);
/// Exit polling interval while waiting for a daemon to die.
const EXIT_POLL: Duration = Duration::from_millis(50);
/// The cmdline identity probe may spawn `ps` on non-Linux targets, so run it every Nth poll only.
const IDENTITY_POLL_DIV: u32 = 4;

/// One signal delivered to a daemon process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DaemonSignal {
  Term,
  Kill,
}

impl DaemonSignal {
  #[cfg(unix)]
  const fn libc(self) -> libc::c_int {
    match self {
      Self::Term => libc::SIGTERM,
      Self::Kill => libc::SIGKILL,
    }
  }
}

#[cfg(target_os = "linux")]
enum PidfdSendOutcome {
  Sent,
  NotSupported,
  Failed,
}

/// A process pinned for signalling.
///
/// On Linux the returned `pidfd` is opened *before* identity verification so a
/// recycled PID can never receive the signal. Elsewhere the command line is
/// re-verified right before every signal on a blocking worker, keeping `ps`
/// off Core 0.
struct PidHandle {
  pid: u32,
  #[cfg(unix)]
  sock_path: PathBuf,
  #[cfg(target_os = "linux")]
  pidfd: Option<OwnedFd>,
}

impl PidHandle {
  async fn open(pid: u32, sock_path: &Path, trusted: bool) -> Option<Self> {
    // Pin the pidfd *before* reading `/proc/{pid}` so PID reuse between
    // verification and `pidfd_open` cannot redirect the signal to a stranger.
    #[cfg(target_os = "linux")]
    let pidfd = pidfd_open(pid);
    if !trusted && !pid_is_daemon_async(pid, sock_path).await {
      return None;
    }
    Some(Self {
      pid,
      #[cfg(unix)]
      sock_path: sock_path.to_path_buf(),
      #[cfg(target_os = "linux")]
      pidfd,
    })
  }

  async fn send(&self, sig: DaemonSignal) -> bool {
    #[cfg(target_os = "linux")]
    {
      if let Some(ref fd) = self.pidfd {
        match pidfd_send_signal(fd, sig) {
          PidfdSendOutcome::Sent => return true,
          PidfdSendOutcome::Failed => return false,
          PidfdSendOutcome::NotSupported => {}
        }
      }
      // Kernels without `pidfd_open`/`pidfd_send_signal` need a fresh `/proc`
      // check right before falling back to `kill(2)`.
      if !pid_is_daemon_async(self.pid, &self.sock_path).await {
        return false;
      }
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
      // `ps` runs on a blocking worker so a slow host never stalls Core 0.
      if !pid_is_daemon_async(self.pid, &self.sock_path).await {
        return false;
      }
    }
    #[cfg(unix)]
    {
      // SAFETY: `pid_is_daemon` (or a pinned `pidfd`) was verified right before
      // this signal, and `kill(pid, sig)` writes no caller memory.
      unsafe { libc::kill(self.pid as libc::pid_t, sig.libc()) == 0 }
    }
    #[cfg(windows)]
    {
      let _ = sig;
      daemon_kill_win(self.pid)
    }
  }
}

#[cfg(target_os = "linux")]
fn pidfd_open(pid: u32) -> Option<OwnedFd> {
  // SAFETY: `pidfd_open` only observes `pid`; the returned descriptor is owned by us.
  let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, pid as libc::c_long, 0 as libc::c_long) };
  if raw < 0 {
    // Kernels before 5.3 return `ENOSYS`; the caller falls back to `/proc` checks.
    return None;
  }
  let fd = RawFd::try_from(raw).ok()?;
  // SAFETY: `raw` is a fresh, uniquely owned descriptor returned by `pidfd_open`.
  Some(unsafe { OwnedFd::from_raw_fd(fd) })
}

#[cfg(target_os = "linux")]
fn pidfd_send_signal(fd: &OwnedFd, sig: DaemonSignal) -> PidfdSendOutcome {
  // SAFETY: `fd` is an open pidfd; `null_mut()` means "no siginfo", which
  // `pidfd_send_signal` accepts, and no pointer outlives the call.
  let rc = unsafe {
    libc::syscall(
      libc::SYS_pidfd_send_signal,
      fd.as_raw_fd() as libc::c_long,
      sig.libc() as libc::c_long,
      null_mut::<libc::siginfo_t>(),
      0 as libc::c_long,
    )
  };
  if rc == 0 {
    return PidfdSendOutcome::Sent;
  }
  if IoError::last_os_error().raw_os_error() == Some(libc::ENOSYS) {
    PidfdSendOutcome::NotSupported
  } else {
    PidfdSendOutcome::Failed
  }
}

/// Cheap liveness probe used to prune status files of processes that died without cleanup.
#[must_use]
pub fn pid_alive(pid: u32) -> bool {
  if pid == 0 {
    return false;
  }
  #[cfg(unix)]
  {
    // SAFETY: `kill` with signal 0 only performs an existence/permission check.
    let res = unsafe { libc::kill(pid as libc::pid_t, 0) };
    if res == 0 {
      return true;
    }
    // A live process owned by another user answers `EPERM` instead of `ESRCH`.
    IoError::last_os_error().raw_os_error() == Some(libc::EPERM)
  }
  #[cfg(windows)]
  {
    daemon_alive(pid)
  }
}

#[cfg(unix)]
fn daemon_alive(pid: u32) -> bool {
  // SAFETY: `kill(pid, 0)` only probes process existence and delivers no signal.
  unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

#[cfg(windows)]
fn daemon_alive(pid: u32) -> bool {
  const STILL_ACTIVE: u32 = 259;
  if pid == 0 {
    return false;
  }
  // SAFETY: opens process with limited query right only and closes immediately.
  let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
  if h.is_null() {
    return false;
  }
  let mut code = 0u32;
  // SAFETY: `h` is a live process handle and `code` is valid writable storage.
  let alive = unsafe { GetExitCodeProcess(h, &raw mut code) != 0 } && code == STILL_ACTIVE;
  // SAFETY: closing the handle opened above.
  unsafe {
    let _ = CloseHandle(h);
  }
  alive
}

#[cfg(windows)]
fn daemon_kill_win(pid: u32) -> bool {
  if pid == 0 {
    return false;
  }
  // SAFETY: opens process with terminate right only and closes immediately.
  let h = unsafe { OpenProcess(PROCESS_TERMINATE, 0, pid) };
  if h.is_null() {
    return false;
  }
  // SAFETY: `h` is a valid process handle owned here.
  let ok = unsafe { TerminateProcess(h, 1) != 0 };
  // SAFETY: closing the handle opened above.
  unsafe {
    let _ = CloseHandle(h);
  }
  ok
}

/// Verifies exact argument boundaries (`--daemon` plus the matching `--sock <path>`).
///
/// A `--daemon` process without an explicit `--sock` binds the default socket, so it must not
/// match a custom path: an inexact match would let `--restart` kill a foreign daemon.
#[cfg(not(windows))]
fn arg_iter_is_daemon<'a>(mut it: impl Iterator<Item = &'a [u8]>, sock: &[u8]) -> bool {
  let mut is_daemon = false;
  let mut sock_matched = false;
  while let Some(tok) = it.next() {
    let clean = trim_quote(tok);
    if clean == b"--daemon" {
      is_daemon = true;
    } else if clean == b"--sock" {
      if it.next().map(trim_quote) != Some(sock) {
        return false;
      }
      sock_matched = true;
    } else if let Some(val) = clean.strip_prefix(b"--sock=") {
      if trim_quote(val) != sock {
        return false;
      }
      sock_matched = true;
    }
  }
  is_daemon && sock_matched
}

/// Strips the quotes `shell_quote` adds around paths that contain spaces.
#[cfg(not(windows))]
fn trim_quote(mut tok: &[u8]) -> &[u8] {
  while let Some((first, rest)) = tok.split_first() {
    if *first == b'"' || *first == b'\'' {
      tok = rest;
    } else {
      break;
    }
  }
  while let Some((last, rest)) = tok.split_last() {
    if *last == b'"' || *last == b'\'' {
      tok = rest;
    } else {
      break;
    }
  }
  tok
}

/// Reads the effective uid of `pid` from `/proc/{pid}/status`.
#[cfg(target_os = "linux")]
fn pid_uid(pid: u32) -> Option<u32> {
  let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
  let line = status.lines().find(|l| l.starts_with("Uid:"))?;
  line.split_whitespace().nth(2)?.parse().ok()
}

#[cfg(all(unix, not(target_os = "linux")))]
fn pid_uid(pid: u32) -> Option<u32> {
  let out = Command::new("ps")
    .args(["-ww", "-p", &pid.to_string(), "-o", "uid="])
    .output()
    .ok()?;
  String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

/// Verifies a recorded pid still belongs to the daemon bound to `sock_path` before signalling it.
#[cfg(unix)]
fn pid_is_daemon(pid: u32, sock_path: &Path) -> bool {
  let sock = sock_path.to_string_lossy();
  #[cfg(target_os = "linux")]
  {
    // SAFETY: `geteuid` takes no arguments and cannot fail.
    if pid_uid(pid) != Some(unsafe { libc::geteuid() }) {
      return false;
    }
    let Ok(raw) = fs::read(format!("/proc/{pid}/cmdline")) else {
      return false;
    };
    // Compare raw argument bytes so a full `/proc` scan allocates nothing per process.
    arg_iter_is_daemon(
      raw.split(|&b| b == 0).filter(|arg| !arg.is_empty()),
      sock.as_bytes(),
    )
  }
  #[cfg(all(unix, not(target_os = "linux")))]
  {
    // SAFETY: `geteuid` takes no arguments and cannot fail.
    if pid_uid(pid) != Some(unsafe { libc::geteuid() }) {
      return false;
    }
    // `-ww` disables the default column truncation, which would cut off `--sock <path>` and make
    // an unrelated daemon look like a match.
    let Ok(out) = Command::new("ps")
      .args(["-ww", "-p", &pid.to_string(), "-o", "command="])
      .output()
    else {
      return false;
    };
    arg_iter_is_daemon(
      out
        .stdout
        .split(|b| b.is_ascii_whitespace())
        .filter(|arg| !arg.is_empty()),
      sock.as_bytes(),
    )
  }
  #[cfg(windows)]
  {
    // No portable command-line probe without extra crates: only trust a pid answered by Pong.
    let _ = (pid, sock);
    false
  }
}

async fn pid_is_daemon_async(pid: u32, sock_path: &Path) -> bool {
  #[cfg(unix)]
  {
    let sock_path = sock_path.to_path_buf();
    spawn_blocking(move || pid_is_daemon(pid, &sock_path))
      .await
      .unwrap_or(false)
  }
  #[cfg(windows)]
  {
    let _ = (pid, sock_path);
    false
  }
}

/// Locates a daemon by scanning same-UID process command lines, covering daemons started before pid files.
#[cfg(target_os = "linux")]
fn find_daemon_pid(sock_path: &Path) -> Option<u32> {
  let self_pid = process::id();
  let rd = fs::read_dir("/proc").ok()?;
  for entry in rd.flatten() {
    let Ok(name) = entry.file_name().into_string() else {
      continue;
    };
    let Ok(pid) = name.parse::<u32>() else {
      continue;
    };
    if pid != self_pid && pid_is_daemon(pid, sock_path) {
      return Some(pid);
    }
  }
  None
}

#[cfg(all(unix, not(target_os = "linux")))]
fn find_daemon_pid(sock_path: &Path) -> Option<u32> {
  // SAFETY: `geteuid` takes no arguments and cannot fail.
  let euid = unsafe { libc::geteuid() };
  // `-ww` keeps the whole argument list: truncated output would hide `--sock <path>`.
  let out = Command::new("ps")
    .args(["-ww", "-u", &euid.to_string(), "-o", "pid=,command="])
    .output()
    .ok()?;
  let sock = sock_path.to_string_lossy();
  String::from_utf8_lossy(&out.stdout)
    .lines()
    .find_map(|line| {
      let line = line.trim_start();
      let (pid_str, cmd) = line.split_once(' ')?;
      let pid: u32 = pid_str.parse().ok()?;
      if pid == process::id()
        || !arg_iter_is_daemon(cmd.split_whitespace().map(str::as_bytes), sock.as_bytes())
      {
        return None;
      }
      Some(pid)
    })
}

async fn find_daemon_pid_async(sock_path: &Path) -> Option<u32> {
  #[cfg(unix)]
  {
    let sock_path = sock_path.to_path_buf();
    spawn_blocking(move || find_daemon_pid(&sock_path))
      .await
      .ok()
      .flatten()
  }
  #[cfg(windows)]
  {
    let _ = sock_path;
    None
  }
}

/// True when the process is gone, or no longer the daemon bound to `sock_path`.
async fn daemon_gone_async(pid: u32, sock_path: &Path) -> bool {
  if !daemon_alive(pid) {
    return true;
  }
  #[cfg(unix)]
  {
    // A zombie keeps `kill(pid, 0)` succeeding but loses its cmdline; check off Core 0.
    !pid_is_daemon_async(pid, sock_path).await
  }
  #[cfg(windows)]
  {
    let _ = sock_path;
    false
  }
}

async fn daemon_wait_exit(pid: u32, sock_path: &Path, dur: Duration) -> bool {
  let deadline = Instant::now() + dur;
  let mut tick = 0u32;
  loop {
    if tick.is_multiple_of(IDENTITY_POLL_DIV) {
      if daemon_gone_async(pid, sock_path).await {
        return true;
      }
    } else if !daemon_alive(pid) {
      return true;
    }
    tick = tick.wrapping_add(1);
    if Instant::now() >= deadline {
      return false;
    }
    sleep(EXIT_POLL).await;
  }
}

/// Stops the daemon that owns `sock_path`, escalating from the UDS ping to `SIGTERM`/`SIGKILL`.
///
/// Returns the stopped pid, or `None` when no daemon was running. Stale socket/pid files are
/// removed only when nothing owns the socket, so a wedged daemon is never orphaned silently.
pub async fn stop_daemon(sock_path: &Path) -> Result<Option<u32>> {
  let probe = probe_daemon(sock_path).await;
  let pid = match probe {
    PingProbe::Alive(pid) => Some(pid),
    PingProbe::Unreachable | PingProbe::Unresponsive => match read_daemon_pid(sock_path) {
      Some(pid) if pid_is_daemon_async(pid, sock_path).await => Some(pid),
      _ => find_daemon_pid_async(sock_path).await,
    },
  };
  // A pid answered by Pong is trusted as the daemon; recorded pid files are verified first.
  let trusted = matches!(probe, PingProbe::Alive(_));
  let handle_opt = match pid {
    Some(pid) => PidHandle::open(pid, sock_path, trusted).await,
    None => None,
  };
  let Some(handle) = handle_opt else {
    if matches!(probe, PingProbe::Unresponsive) {
      return Err(Error::Ipc(format!(
        "daemon on {} accepts connections but does not answer ping; kill it manually",
        sock_path.display()
      )));
    }
    purge_daemon_file(sock_path);
    return Ok(None);
  };
  let pid = handle.pid;
  if !daemon_alive(pid) {
    purge_daemon_file(sock_path);
    return Ok(None);
  }
  let _ = handle.send(DaemonSignal::Term).await;
  if !daemon_wait_exit(pid, sock_path, TERM_GRACE).await {
    if !daemon_alive(pid) {
      purge_daemon_file(sock_path);
      return Ok(Some(pid));
    }
    let _ = handle.send(DaemonSignal::Kill).await;
    if !daemon_wait_exit(pid, sock_path, KILL_GRACE).await {
      return Err(Error::Ipc(format!(
        "daemon {pid} did not exit after SIGKILL"
      )));
    }
  }
  // A hard-killed daemon cannot unlink its socket; a concurrently spawned one keeps it.
  if !matches!(probe_daemon(sock_path).await, PingProbe::Alive(_)) {
    purge_daemon_file(sock_path);
  }
  Ok(Some(pid))
}

/// Starts (or attaches to) the per-user daemon and returns its pid.
pub async fn ensure_daemon_pid(sock_path: &Path, extra_arg_li: &[String]) -> Result<u32> {
  let mut stream = super::ensure_daemon_connected(sock_path, extra_arg_li).await?;
  send_ipc(&mut stream, &IpcReq::Ping).await?;
  match recv_ipc::<IpcResp>(&mut stream).await? {
    IpcResp::Pong { pid } => Ok(pid),
    other => Err(Error::Ipc(format!(
      "unexpected IPC response while reading daemon pid: {other:?}"
    ))),
  }
}
