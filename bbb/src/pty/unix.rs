#[cfg(not(target_os = "linux"))]
use std::ffi::CStr;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::mem::zeroed;
use std::{
  cell::Cell,
  collections::VecDeque,
  env,
  ffi::CString,
  io::{Error as IoError, ErrorKind},
  os::fd::RawFd,
  path::Path,
  ptr,
  rc::Rc,
  sync::mpsc::{Receiver, Sender, channel},
  thread::{self, JoinHandle},
  time::Duration,
};

use bytes::Bytes;
#[cfg(target_os = "linux")]
use libc::TIOCGPTN;
#[cfg(target_os = "macos")]
use libc::TIOCPTYGNAME;
#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
use libc::ptsname;
use libc::{
  _exit, EAGAIN, EBADF, EINTR, EIO, EWOULDBLOCK, F_GETFD, F_GETFL, F_SETFD, F_SETFL, FD_CLOEXEC,
  O_NOCTTY, O_NONBLOCK, O_RDWR, POLLERR, POLLHUP, POLLIN, POLLNVAL, POLLOUT, SIGHUP, SIGKILL,
  TIOCSCTTY, TIOCSWINSZ, WEXITSTATUS, WIFEXITED, WIFSIGNALED, WNOHANG, WTERMSIG, c_char, c_int,
  c_void, close, dup2, execve, fcntl, fork, grantpt, ioctl, kill, open, pipe, poll, pollfd,
  posix_openpt, read, setsid, unlockpt, waitpid, winsize, write,
};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use libc::{IUTF8, TCSANOW, tcgetattr, tcsetattr, termios};
use qio::chan::{AsyncRx, MTx, TrySendErr, mpsc};

use super::{PtyEvent, PtySpec};
use crate::{Error, Result};

const EVT_CAP: usize = 256;
const READ_CHUNK: usize = 16 * 1024;

enum PollCmd {
  Add {
    id: u64,
    fd: RawFd,
    pid: c_int,
    tx: MTx<mpsc::Ring<PtyEvent>>,
  },
  Write {
    id: u64,
    data: Vec<u8>,
  },
  Resize {
    id: u64,
    col_cnt: u16,
    row_cnt: u16,
  },
  Remove {
    id: u64,
    terminate: bool,
  },
  Shutdown,
}

struct PollSlot {
  id: u64,
  fd: RawFd,
  pid: c_int,
  tx: MTx<mpsc::Ring<PtyEvent>>,
  rx_pending: Option<PtyEvent>,
  tx_queue: VecDeque<u8>,
  eof_seen: bool,
}

struct ImpReactorInner {
  cmd_tx: Sender<PollCmd>,
  wake_wr: RawFd,
  thread_opt: Option<JoinHandle<()>>,
}

impl ImpReactorInner {
  fn send_cmd(&self, cmd: PollCmd) {
    let _ = self.cmd_tx.send(cmd);
    self.wake();
  }

  fn wake(&self) {
    let b = [1u8; 1];
    // SAFETY: `wake_wr` stays open until `ImpReactorInner::drop` joins the poller thread.
    unsafe {
      let _ = write(self.wake_wr, b.as_ptr().cast::<c_void>(), 1);
    }
  }
}

impl Drop for ImpReactorInner {
  fn drop(&mut self) {
    self.send_cmd(PollCmd::Shutdown);
    if let Some(h) = self.thread_opt.take() {
      let _ = h.join();
    }
    // SAFETY: poller thread finished and closed `wake_rd`; `wake_wr` is ours to close.
    unsafe {
      let _ = close(self.wake_wr);
    }
  }
}

pub(super) struct ImpReactor {
  inner: Rc<ImpReactorInner>,
  next_id: Cell<u64>,
}

impl ImpReactor {
  pub(super) fn new() -> Result<Self> {
    let mut fds = [0 as RawFd; 2];
    // SAFETY: `fds` points to 2 valid uninitialized RawFds.
    if unsafe { pipe(fds.as_mut_ptr()) } < 0 {
      return Err(Error::Io(IoError::last_os_error()));
    }
    let wake_rd = fds[0];
    let wake_wr = fds[1];
    set_nonblock_cloexec(wake_rd)?;
    set_nonblock_cloexec(wake_wr)?;

    let (cmd_tx, cmd_rx) = channel();
    let handle = thread::Builder::new()
      .name("bbb-pty-poll".into())
      .spawn(move || poll_loop(wake_rd, cmd_rx))
      .map_err(Error::Io)?;

    Ok(Self {
      inner: Rc::new(ImpReactorInner {
        cmd_tx,
        wake_wr,
        thread_opt: Some(handle),
      }),
      next_id: Cell::new(1),
    })
  }

  pub(super) fn spawn(&self, spec: &PtySpec<'_>) -> Result<ImpSession> {
    let (master_fd, slave_path) = open_pty_pair()?;
    let pid = spawn_pty_child(master_fd, &slave_path, spec)?;

    let id = self.next_id.get();
    self.next_id.set(id.wrapping_add(1));

    let (tx, rx) = mpsc::bounded_block_async(EVT_CAP);
    self.inner.send_cmd(PollCmd::Add {
      id,
      fd: master_fd,
      pid,
      tx,
    });

    Ok(ImpSession {
      id,
      rx,
      inner: Rc::clone(&self.inner),
      closed: false,
    })
  }
}

pub(super) struct ImpSession {
  id: u64,
  rx: AsyncRx<mpsc::Ring<PtyEvent>>,
  inner: Rc<ImpReactorInner>,
  closed: bool,
}

impl ImpSession {
  pub(super) fn write(&mut self, data: &[u8]) -> Result<()> {
    if self.closed {
      return Err(Error::Closed);
    }
    if data.is_empty() {
      return Ok(());
    }
    self
      .inner
      .cmd_tx
      .send(PollCmd::Write {
        id: self.id,
        data: data.to_vec(),
      })
      .map_err(|_| Error::Closed)?;
    self.inner.wake();
    Ok(())
  }

  pub(super) fn resize(&mut self, col_cnt: u16, row_cnt: u16) -> Result<()> {
    if self.closed {
      return Err(Error::Closed);
    }
    self
      .inner
      .cmd_tx
      .send(PollCmd::Resize {
        id: self.id,
        col_cnt,
        row_cnt,
      })
      .map_err(|_| Error::Closed)?;
    self.inner.wake();
    Ok(())
  }

  pub(super) async fn recv(&self) -> Option<PtyEvent> {
    self.rx.recv().await.ok()
  }

  pub(super) fn try_recv(&self) -> Option<PtyEvent> {
    self.rx.try_recv().ok()
  }

  pub(super) fn terminate(&mut self) {
    if !self.closed {
      self.closed = true;
      self.inner.send_cmd(PollCmd::Remove {
        id: self.id,
        terminate: true,
      });
    }
  }
}

impl Drop for ImpSession {
  fn drop(&mut self) {
    self.terminate();
  }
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
  // SAFETY: the ioctl above filled `buf` with a NUL-terminated slave device path.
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

fn wait_child_status(pid: c_int, block: bool) -> Option<i32> {
  let mut status: c_int = 0;
  let opt = if block { 0 } else { WNOHANG };
  loop {
    // SAFETY: `pid` is a valid direct child spawned by `fork()`.
    let res = unsafe { waitpid(pid, &raw mut status, opt) };
    if res < 0 && IoError::last_os_error().raw_os_error() == Some(EINTR) {
      continue;
    }
    if res != pid {
      return None;
    }
    if WIFEXITED(status) {
      return Some(WEXITSTATUS(status));
    }
    if WIFSIGNALED(status) {
      return Some(128 + WTERMSIG(status));
    }
    return Some(1);
  }
}

fn reap_slot(mut slot: PollSlot, terminate: bool) {
  // SAFETY: `slot.fd` is exclusively owned by this poller thread.
  unsafe {
    let _ = close(slot.fd);
  }
  if terminate {
    // SAFETY: send SIGHUP then SIGKILL if child is still alive before reaping to avoid zombies.
    unsafe {
      let _ = kill(-slot.pid, SIGHUP);
      if wait_child_status(slot.pid, false).is_none() {
        let _ = kill(-slot.pid, SIGKILL);
        let _ = kill(slot.pid, SIGKILL);
        let _ = wait_child_status(slot.pid, true);
      }
    }
  } else {
    flush_slot_pending(&mut slot, 50);
    // Bound wait to a short non-blocking poll so one background orphan never freezes the shared poller.
    let mut code_opt = wait_child_status(slot.pid, false);
    if code_opt.is_none() {
      for _ in 0..5 {
        thread::sleep(Duration::from_millis(2));
        code_opt = wait_child_status(slot.pid, false);
        if code_opt.is_some() {
          break;
        }
      }
    }
    let code = code_opt.unwrap_or_else(|| {
      // SAFETY: PTY slave is closed; signal child process group so exiting state converges promptly.
      unsafe {
        let _ = kill(-slot.pid, SIGHUP);
      }
      wait_child_status(slot.pid, false).unwrap_or(0)
    });
    let mut evt = Some(PtyEvent::Exit(code));
    for _ in 0..25 {
      let Some(e) = evt.take() else { break };
      match slot.tx.try_send(e) {
        Ok(()) | Err(TrySendErr::Closed(_)) => break,
        Err(TrySendErr::Full(returned)) => {
          evt = Some(returned);
          thread::sleep(Duration::from_millis(2));
        }
      }
    }
  }
}

fn flush_slot_pending(slot: &mut PollSlot, max_spins: usize) {
  for _ in 0..=max_spins {
    let Some(evt) = slot.rx_pending.take() else {
      return;
    };
    match slot.tx.try_send(evt) {
      Ok(()) => return,
      Err(TrySendErr::Closed(_)) => {
        slot.eof_seen = true;
        return;
      }
      Err(TrySendErr::Full(returned)) => {
        slot.rx_pending = Some(returned);
        if max_spins == 0 {
          return;
        }
        thread::sleep(Duration::from_millis(2));
      }
    }
  }
}

fn poll_loop(wake_rd: RawFd, cmd_rx: Receiver<PollCmd>) {
  let mut slot_li: Vec<PollSlot> = Vec::new();
  let mut pfd_li: Vec<pollfd> = Vec::new();
  let mut remove_idx_li: Vec<usize> = Vec::new();
  let mut read_buf = [0u8; READ_CHUNK];
  let mut wake_drain = [0u8; 64];

  loop {
    while let Ok(cmd) = cmd_rx.try_recv() {
      match cmd {
        PollCmd::Shutdown => {
          for slot in slot_li.drain(..) {
            reap_slot(slot, true);
          }
          // SAFETY: closing reactor-owned wake pipe read end on shutdown.
          unsafe {
            let _ = close(wake_rd);
          }
          return;
        }
        PollCmd::Add { id, fd, pid, tx } => {
          slot_li.push(PollSlot {
            id,
            fd,
            pid,
            tx,
            rx_pending: None,
            tx_queue: VecDeque::new(),
            eof_seen: false,
          });
        }
        PollCmd::Write { id, data } => {
          if let Some(slot) = slot_li.iter_mut().find(|s| s.id == id) {
            slot.tx_queue.extend(data);
          }
        }
        PollCmd::Resize {
          id,
          col_cnt,
          row_cnt,
        } => {
          if let Some(slot) = slot_li.iter().find(|s| s.id == id) {
            let ws = winsize {
              ws_row: row_cnt.max(1),
              ws_col: col_cnt.max(1),
              ws_xpixel: 0,
              ws_ypixel: 0,
            };
            // SAFETY: valid PTY master fd receiving `TIOCSWINSZ`.
            unsafe {
              let _ = ioctl(slot.fd, TIOCSWINSZ, &raw const ws);
            }
          }
        }
        PollCmd::Remove { id, terminate } => {
          if let Some(pos) = slot_li.iter().position(|s| s.id == id) {
            let slot = slot_li.swap_remove(pos);
            reap_slot(slot, terminate);
          }
        }
      }
    }

    pfd_li.clear();
    pfd_li.push(pollfd {
      fd: wake_rd,
      events: POLLIN,
      revents: 0,
    });
    let mut any_backpressured = false;
    for slot in &mut slot_li {
      flush_slot_pending(slot, 0);
      // Flush any immediately writable queued input before polling.
      flush_slot_write(slot);
      let mut ev = if slot.rx_pending.is_none() {
        POLLIN
      } else {
        any_backpressured = true;
        0
      };
      if !slot.tx_queue.is_empty() {
        ev |= POLLOUT;
      }
      pfd_li.push(pollfd {
        fd: slot.fd,
        events: ev,
        revents: 0,
      });
    }

    let poll_ms = if any_backpressured { 10 } else { 250 };
    // SAFETY: `pfd_li` contains valid descriptors (`wake_rd` + live master PTY fds).
    let rc = unsafe { poll(pfd_li.as_mut_ptr(), pfd_li.len() as libc::nfds_t, poll_ms) };
    if rc < 0 {
      let err = IoError::last_os_error();
      if err.kind() == ErrorKind::Interrupted {
        continue;
      }
      break;
    }

    if (pfd_li[0].revents & POLLIN) != 0 {
      loop {
        // SAFETY: draining non-blocking wakeup pipe.
        let n = unsafe {
          read(
            wake_rd,
            wake_drain.as_mut_ptr().cast::<c_void>(),
            wake_drain.len(),
          )
        };
        if n <= 0 {
          break;
        }
      }
    }

    remove_idx_li.clear();
    for (idx, pfd) in pfd_li.iter().skip(1).enumerate() {
      let slot = &mut slot_li[idx];
      if (pfd.revents & POLLOUT) != 0 {
        flush_slot_write(slot);
      }
      if (pfd.revents & POLLIN) != 0 {
        loop {
          // SAFETY: non-blocking read from PTY master into stack buffer.
          let n = unsafe {
            read(
              slot.fd,
              read_buf.as_mut_ptr().cast::<c_void>(),
              read_buf.len(),
            )
          };
          if n > 0 {
            let slice = &read_buf[..n as usize];
            match slot
              .tx
              .try_send(PtyEvent::Output(Bytes::copy_from_slice(slice)))
            {
              Ok(()) => {}
              Err(TrySendErr::Full(returned)) => {
                // Pause reads for this slot instead of stalling other sessions or Ctrl-C writes.
                slot.rx_pending = Some(returned);
                break;
              }
              Err(TrySendErr::Closed(_)) => {
                slot.eof_seen = true;
                break;
              }
            }
          } else if n == 0 {
            slot.eof_seen = true;
            break;
          } else {
            let code = IoError::last_os_error().raw_os_error().unwrap_or(0);
            if code == EINTR {
              continue;
            }
            if code == EAGAIN || code == EWOULDBLOCK {
              break;
            }
            if code == EIO || code == EBADF {
              slot.eof_seen = true;
            }
            break;
          }
        }
      }
      if (pfd.revents & (POLLHUP | POLLERR | POLLNVAL)) != 0 || slot.eof_seen {
        remove_idx_li.push(idx);
      }
    }
    for idx in remove_idx_li.drain(..).rev() {
      let slot = slot_li.swap_remove(idx);
      reap_slot(slot, false);
    }
  }
}

fn flush_slot_write(slot: &mut PollSlot) {
  while !slot.tx_queue.is_empty() {
    let (front, _) = slot.tx_queue.as_slices();
    if front.is_empty() {
      slot.tx_queue.make_contiguous();
      continue;
    }
    // SAFETY: non-blocking write of contiguous slice into owned PTY master fd.
    let n = unsafe { write(slot.fd, front.as_ptr().cast::<c_void>(), front.len()) };
    if n > 0 {
      slot.tx_queue.drain(..n as usize);
    } else {
      let code = IoError::last_os_error().raw_os_error().unwrap_or(0);
      if code == EINTR {
        continue;
      }
      break;
    }
  }
}
