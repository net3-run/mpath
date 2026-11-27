#[cfg(not(target_os = "linux"))]
use std::ffi::CStr;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::mem::zeroed;
use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  env,
  ffi::CString,
  io::Error as IoError,
  os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
  path::Path,
  ptr,
  rc::Rc,
  time::Duration,
};

use bytes::{Buf, Bytes};
#[cfg(target_os = "linux")]
use libc::TIOCGPTN;
#[cfg(target_os = "macos")]
use libc::TIOCPTYGNAME;
#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
use libc::ptsname;
use libc::{
  _exit, EAGAIN, EINTR, EWOULDBLOCK, F_GETFD, F_GETFL, F_SETFD, F_SETFL, FD_CLOEXEC, O_CLOEXEC,
  O_NOCTTY, O_NONBLOCK, O_RDWR, SIGHUP, SIGKILL, TIOCSCTTY, TIOCSWINSZ, c_char, c_int, c_void,
  close, dup2, execve, fcntl, fork, grantpt, ioctl, kill, open, posix_openpt, read, setsid,
  unlockpt, winsize, write,
};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use libc::{IUTF8, TCSANOW, tcgetattr, tcsetattr, termios};
use qio::{
  Either,
  chan::{AsyncRx, MAsyncTx, mpsc},
  select, spawn_local,
  sync::{AbortSource, Notify},
  time::timeout,
  watch::{ProcExitStatus, RawPollKind, wait_proc_exit, wait_raw_fd},
};

use super::{PtyEvent, PtySpec};
use crate::{Error, Result};

const EVT_CAP: usize = 256;
const READ_CHUNK: usize = 16 * 1024;
const EXIT_DRAIN_GRACE: Duration = Duration::from_millis(50);
const REAP_GRACE_FIRST: Duration = Duration::from_millis(50);
const REAP_GRACE_AFTER_HUP: Duration = Duration::from_millis(80);
const EXIT_EVENT_SEND_TIMEOUT: Duration = Duration::from_millis(200);

struct PtyShared {
  // `-1` once `pty_io_task` closes the owned master descriptor after polling ends.
  fd: Cell<RawFd>,
  /// Slave device path, kept so window-size changes also work before the child opens it.
  slave_path: CString,
  pid: c_int,
  child_exit: Cell<Option<i32>>,
  stop: AbortSource,
  tx_queue: RefCell<VecDeque<Bytes>>,
  tx_notify: Notify,
  exit_notify: Notify,
}

/// Zero-thread single-reactor Unix PTY spawner backed by `qio::watch`.
pub(super) struct ImpReactor;

impl ImpReactor {
  pub(super) fn new() -> Result<Self> {
    Ok(Self)
  }

  pub(super) fn spawn(&self, spec: &PtySpec<'_>) -> Result<ImpSession> {
    let (master_fd, slave_path) = open_pty_pair()?;
    // SAFETY: `master_fd` is newly created and owned uniquely until handed to `pty_io_task`.
    let owned_fd = unsafe { OwnedFd::from_raw_fd(master_fd) };
    // BSD/macOS discard whatever is still queued on the master once the last slave closes (the
    // child exiting does that), which races with the reaper: a fast `cmd; exit` then delivers its
    // exit status but none of its output. Linux keeps the queue, so the descriptor is only taken
    // where it is needed, and never leaks into an exec'd child (`O_CLOEXEC`).
    let slave_hold = if cfg!(any(
      target_os = "macos",
      target_os = "ios",
      target_os = "freebsd",
      target_os = "netbsd",
      target_os = "openbsd",
      target_os = "dragonfly"
    )) {
      // SAFETY: `slave_path` is a NUL-terminated device path owned by this PTY.
      let raw = unsafe { open(slave_path.as_ptr(), O_RDWR | O_NOCTTY | O_CLOEXEC) };
      if raw < 0 {
        return Err(Error::Io(IoError::last_os_error()));
      }
      // SAFETY: `raw` is a freshly opened descriptor owned uniquely by this call.
      Some(unsafe { OwnedFd::from_raw_fd(raw) })
    } else {
      None
    };
    let pid = spawn_pty_child(owned_fd.as_raw_fd(), &slave_path, spec)?;

    let (evt_tx, evt_rx) = mpsc::bounded_async(EVT_CAP);
    let shared = Rc::new(PtyShared {
      fd: Cell::new(owned_fd.as_raw_fd()),
      slave_path,
      pid,
      child_exit: Cell::new(None),
      stop: AbortSource::new(),
      tx_queue: RefCell::new(VecDeque::new()),
      tx_notify: Notify::new(),
      exit_notify: Notify::new(),
    });

    // Register pidfd reaper immediately after fork so PID reuse cannot occur even if
    // the child exits before `pty_io_task` finishes draining the PTY buffer.
    let reaper_shared = Rc::clone(&shared);
    spawn_local(async move {
      let code = match wait_proc_exit(pid as u32).await {
        Ok(ProcExitStatus::Exited(c)) => c,
        Ok(ProcExitStatus::Signaled(sig)) => 128 + sig,
        Err(_) => 0,
      };
      reaper_shared.child_exit.set(Some(code));
      reaper_shared.exit_notify.notify_waiter_li();
    })
    .detach();

    spawn_local(pty_io_task(
      owned_fd,
      Rc::clone(&shared),
      evt_tx,
      slave_hold.is_some(),
    ))
    .detach();

    Ok(ImpSession {
      shared,
      rx: evt_rx,
      closed: false,
      _slave_hold: slave_hold,
    })
  }
}

pub(super) struct ImpSession {
  shared: Rc<PtyShared>,
  rx: AsyncRx<mpsc::Ring<PtyEvent>>,
  closed: bool,
  /// Keeps the slave side alive so BSD/macOS masters keep returning buffered output after the
  /// child exits; `None` on platforms that already keep the queue.
  _slave_hold: Option<OwnedFd>,
}

impl ImpSession {
  pub(super) fn write(&mut self, data: &[u8]) -> Result<()> {
    if self.closed {
      return Err(Error::Closed);
    }
    let fd = self.shared.fd.get();
    if fd < 0 {
      return Err(Error::Closed);
    }
    if data.is_empty() {
      return Ok(());
    }

    let mut off = 0usize;
    if self.shared.tx_queue.borrow().is_empty() {
      while off < data.len() {
        // SAFETY: fast-path non-blocking write directly into live owned PTY master fd.
        let n = unsafe { write(fd, data[off..].as_ptr().cast::<c_void>(), data.len() - off) };
        if n > 0 {
          off += n as usize;
        } else {
          let code = IoError::last_os_error().raw_os_error().unwrap_or(0);
          if code == EINTR {
            continue;
          }
          if code == EAGAIN || code == EWOULDBLOCK {
            break;
          }
          return Err(Error::Io(IoError::from_raw_os_error(code)));
        }
      }
    }
    if off < data.len() {
      self
        .shared
        .tx_queue
        .borrow_mut()
        .push_back(Bytes::copy_from_slice(&data[off..]));
      self.shared.tx_notify.notify_one();
    }
    Ok(())
  }

  pub(super) fn resize(&mut self, col_cnt: u16, row_cnt: u16) -> Result<()> {
    if self.closed {
      return Err(Error::Closed);
    }
    let fd = self.shared.fd.get();
    if fd < 0 {
      return Err(Error::Closed);
    }
    let ws = winsize {
      ws_row: row_cnt.max(1),
      ws_col: col_cnt.max(1),
      ws_xpixel: 0,
      ws_ypixel: 0,
    };
    // SAFETY: valid PTY master fd receiving `TIOCSWINSZ`.
    if unsafe { ioctl(fd, TIOCSWINSZ, &raw const ws) } >= 0 {
      return Ok(());
    }
    let err = IoError::last_os_error();
    // BSD/macOS reject `TIOCSWINSZ` on the master until the slave device is open, which makes a
    // resize race with child startup. The window size belongs to the PTY pair, so applying it
    // through a transient slave fd is equivalent and always valid.
    if err.raw_os_error() == Some(libc::ENOTTY) && self.set_winsize_via_slave(&ws) {
      return Ok(());
    }
    Err(Error::Io(err))
  }

  /// Applies a window size through the slave device, the only fd that is always a terminal.
  fn set_winsize_via_slave(&self, ws: &winsize) -> bool {
    // SAFETY: `slave_path` is a valid NUL-terminated device path owned by this PTY.
    let slave_fd = unsafe { open(self.shared.slave_path.as_ptr(), O_RDWR | O_NOCTTY) };
    if slave_fd < 0 {
      return false;
    }
    // SAFETY: `slave_fd` was just opened on the slave device and is closed below.
    let ok = unsafe { ioctl(slave_fd, TIOCSWINSZ, ws) } >= 0;
    // SAFETY: `slave_fd` is owned by this function and closed exactly once.
    unsafe { libc::close(slave_fd) };
    ok
  }

  pub(super) async fn recv(&self) -> Option<PtyEvent> {
    self.rx.recv().await.ok()
  }

  pub(super) fn try_recv(&self) -> Option<PtyEvent> {
    self.rx.try_recv().ok()
  }

  pub(super) fn terminate(&mut self) {
    if self.closed {
      return;
    }
    self.closed = true;
    self.shared.stop.abort();
    // Never signal after `wait_proc_exit` has already reaped the PID.
    if self.shared.child_exit.get().is_none() {
      // SAFETY: process group/pid is still live and un-reaped; non-blocking kill avoids blocking reactor.
      unsafe {
        let _ = kill(-self.shared.pid, SIGHUP);
        let _ = kill(-self.shared.pid, SIGKILL);
        let _ = kill(self.shared.pid, SIGKILL);
      }
    }
  }
}

impl Drop for ImpSession {
  fn drop(&mut self) {
    self.terminate();
  }
}

fn flush_pty_write(fd: RawFd, tx_queue: &RefCell<VecDeque<Bytes>>) {
  let mut queue = tx_queue.borrow_mut();
  while let Some(front) = queue.front_mut() {
    if front.is_empty() {
      queue.pop_front();
      continue;
    }
    // SAFETY: non-blocking write of immutable contiguous chunk into live PTY master fd.
    let n = unsafe { write(fd, front.as_ptr().cast::<c_void>(), front.len()) };
    if n > 0 {
      front.advance(n as usize);
      if front.is_empty() {
        queue.pop_front();
      }
    } else {
      let code = IoError::last_os_error().raw_os_error().unwrap_or(0);
      if code == EINTR {
        continue;
      }
      if code != EAGAIN && code != EWOULDBLOCK {
        queue.clear();
      }
      break;
    }
  }
}

enum DrainRes {
  Continue,
  Eof,
}

async fn drain_pty_reads(
  fd: RawFd,
  read_buf: &mut [u8],
  shared: &PtyShared,
  evt_tx: &MAsyncTx<mpsc::Ring<PtyEvent>>,
) -> DrainRes {
  loop {
    // SAFETY: non-blocking read from task-owned PTY master descriptor into stack buffer.
    let n = unsafe { read(fd, read_buf.as_mut_ptr().cast::<c_void>(), read_buf.len()) };
    if n > 0 {
      let evt = PtyEvent::Output(Bytes::copy_from_slice(&read_buf[..n as usize]));
      match select(shared.stop.aborted(), evt_tx.send(evt)).await {
        Either::Left(()) | Either::Right(Err(_)) => return DrainRes::Eof,
        Either::Right(Ok(())) => {}
      }
    } else if n == 0 {
      return DrainRes::Eof;
    } else {
      let code = IoError::last_os_error().raw_os_error().unwrap_or(0);
      if code == EINTR {
        continue;
      }
      if code == EAGAIN || code == EWOULDBLOCK {
        return DrainRes::Continue;
      }
      return DrainRes::Eof;
    }
  }
}

async fn wait_child_exit_bounded(shared: &PtyShared, dur: Duration) -> Option<i32> {
  if let Some(code) = shared.child_exit.get() {
    return Some(code);
  }
  let _ = timeout(dur, async {
    loop {
      let notified = shared.exit_notify.notified();
      if shared.child_exit.get().is_some() {
        break;
      }
      notified.await;
      if shared.child_exit.get().is_some() {
        break;
      }
    }
  })
  .await;
  shared.child_exit.get()
}

async fn pty_io_task(
  master_fd: OwnedFd,
  shared: Rc<PtyShared>,
  evt_tx: MAsyncTx<mpsc::Ring<PtyEvent>>,
  slave_held: bool,
) {
  let fd = master_fd.as_raw_fd();
  let mut read_buf = [0u8; READ_CHUNK];
  let mut eof = false;

  while !shared.stop.is_aborted() && !eof {
    flush_pty_write(fd, &shared.tx_queue);
    if shared.child_exit.get().is_some() {
      // Child already exited; drain buffered output plus brief grace for trailing bytes.
      if matches!(
        drain_pty_reads(fd, &mut read_buf, &shared, &evt_tx).await,
        DrainRes::Eof
      ) {
        break;
      }
      // A held slave descriptor keeps the master from ever reporting EOF, so the grace window
      // only has to cover data that is still in flight; once a read finds nothing, give up.
      while let Ok(Ok(ready)) = timeout(EXIT_DRAIN_GRACE, wait_raw_fd(fd, RawPollKind::Read)).await
      {
        if !(ready.readable || ready.hup || ready.err) {
          continue;
        }
        match drain_pty_reads(fd, &mut read_buf, &shared, &evt_tx).await {
          DrainRes::Eof => break,
          DrainRes::Continue if slave_held => break,
          DrainRes::Continue => {}
        }
      }
      break;
    }

    let kind = if shared.tx_queue.borrow().is_empty() {
      RawPollKind::Read
    } else {
      RawPollKind::ReadWrite
    };
    let exit_fut = async {
      loop {
        let notified = shared.exit_notify.notified();
        if shared.child_exit.get().is_some() {
          break;
        }
        notified.await;
        if shared.child_exit.get().is_some() {
          break;
        }
      }
    };
    let io_or_tx = select(wait_raw_fd(fd, kind), shared.tx_notify.notified());
    match select(shared.stop.aborted(), select(exit_fut, io_or_tx)).await {
      Either::Left(()) => break,
      Either::Right(Either::Left(())) => {
        continue;
      }
      Either::Right(Either::Right(Either::Left(Ok(ready)))) => {
        if ready.writable {
          flush_pty_write(fd, &shared.tx_queue);
        }
        if (ready.readable || ready.hup || ready.err)
          && matches!(
            drain_pty_reads(fd, &mut read_buf, &shared, &evt_tx).await,
            DrainRes::Eof
          )
        {
          eof = true;
        }
      }
      Either::Right(Either::Right(Either::Left(Err(_)))) => {
        eof = true;
      }
      Either::Right(Either::Right(Either::Right(()))) => {}
    }
  }

  // Close `master_fd` only after every `wait_raw_fd` future has been dropped.
  shared.fd.set(-1);
  drop(master_fd);

  if shared.stop.is_aborted() {
    return;
  }

  let code = if let Some(c) = wait_child_exit_bounded(&shared, REAP_GRACE_FIRST).await {
    c
  } else {
    // SAFETY: slave PTY closed; notify child process group without blocking siblings/poller.
    unsafe {
      let _ = kill(-shared.pid, SIGHUP);
    }
    wait_child_exit_bounded(&shared, REAP_GRACE_AFTER_HUP)
      .await
      .unwrap_or(0)
  };
  let _ = timeout(EXIT_EVENT_SEND_TIMEOUT, evt_tx.send(PtyEvent::Exit(code))).await;
}

fn set_nonblock_cloexec(fd: RawFd) -> Result<()> {
  // SAFETY: valid file descriptor passed to standard fcntl F_SETFD/F_SETFL.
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
  Ok(())
}

fn open_pty_pair() -> Result<(RawFd, CString)> {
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
  if let Err(err) = set_nonblock_cloexec(master) {
    // SAFETY: cleaning up failed master PTY descriptor.
    unsafe { close(master) };
    return Err(err);
  }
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
  CString::new(format!("/dev/pts/{ptn}")).map_err(|e| Error::Pty(e.to_string()))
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

fn spawn_pty_child(master_fd: RawFd, slave_path: &CString, spec: &PtySpec<'_>) -> Result<c_int> {
  let shell = env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
  let exec_path = resolve_exec_path(&shell);
  let exec_c = CString::new(exec_path.as_str()).map_err(|e| Error::Pty(e.to_string()))?;
  let shell_c = CString::new(shell.as_str()).map_err(|e| Error::Pty(e.to_string()))?;

  // Pre-build child environment before `fork` so the child only invokes async-signal-safe `execve`.
  let mut env_c_li: Vec<CString> = env::vars()
    .filter(|(k, _)| k != "TERM" && k != "COLORTERM")
    .filter_map(|(k, v)| CString::new(format!("{k}={v}")).ok())
    .collect();
  env_c_li
    .push(CString::new(format!("TERM={}", spec.term)).map_err(|e| Error::Pty(e.to_string()))?);
  env_c_li.push(CString::new("COLORTERM=truecolor").map_err(|e| Error::Pty(e.to_string()))?);
  let mut envp_ptr_li: Vec<*const c_char> = env_c_li.iter().map(|c| c.as_ptr()).collect();
  envp_ptr_li.push(ptr::null());

  let mut arg_c_li: Vec<CString> = Vec::new();
  if spec.cmd_li.is_empty() {
    let base = shell
      .rsplit('/')
      .next()
      .filter(|s| !s.is_empty())
      .unwrap_or("sh");
    let login_argv0 = CString::new(format!("-{base}")).map_err(|e| Error::Pty(e.to_string()))?;
    arg_c_li.push(login_argv0);
  } else {
    arg_c_li.push(shell_c);
    arg_c_li.push(CString::new("-c").map_err(|e| Error::Pty(e.to_string()))?);
    let joined = spec.cmd_li.join(" ");
    arg_c_li.push(CString::new(joined).map_err(|e| Error::Pty(e.to_string()))?);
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
      let slave_fd = open(slave_path.as_ptr(), O_RDWR);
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
