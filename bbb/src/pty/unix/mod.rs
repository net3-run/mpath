mod child;

use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  ffi::CString,
  io::Error as IoError,
  os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
  rc::Rc,
  time::Duration,
};

use bytes::{BufMut, Bytes, BytesMut};
use child::{open_pty_pair, spawn_pty_child};
use hio::{
  Either,
  chan::{AsyncRx, MAsyncTx, mpsc},
  select, spawn_local,
  sync::{AbortSource, Mutex, Notify},
  time::timeout,
  watch::{ProcExitStatus, RawPollKind, wait_proc_exit, wait_raw_fd},
};
use libc::{
  EAGAIN, EINTR, EWOULDBLOCK, O_CLOEXEC, O_NOCTTY, O_RDWR, SIGHUP, SIGKILL, TIOCSWINSZ, c_int,
  c_void, ioctl, kill, open, read, winsize, write,
};

use super::{PtyEvent, PtySpec};
use crate::{Error, Result, batch::flush_fd_queue};

const EVT_CAP: usize = 256;
const READ_CHUNK: usize = 16 * 1024;
const EXIT_DRAIN_GRACE: Duration = Duration::from_millis(50);
const REAP_GRACE_FIRST: Duration = Duration::from_millis(50);
const REAP_GRACE_AFTER_HUP: Duration = Duration::from_millis(80);
const EXIT_EVENT_SEND_TIMEOUT: Duration = Duration::from_millis(200);
/// Hard cap for keystrokes queued behind a stalled child; beyond this the daemon applies
/// backpressure instead of growing without bound.
const MAX_TX_QUEUE_BYTE: usize = 4 * 1024 * 1024;

struct PtyShared {
  // `-1` once `pty_io_task` closes the owned master descriptor after polling ends.
  fd: Cell<RawFd>,
  /// Slave device path, kept so window-size changes also work before the child opens it.
  slave_path: CString,
  pid: c_int,
  child_exit: Cell<Option<i32>>,
  stop: AbortSource,
  tx_queue: RefCell<VecDeque<Bytes>>,
  tx_byte_cnt: Cell<usize>,
  tx_notify: Notify,
  exit_notify: Notify,
}

/// Zero-thread single-reactor Unix PTY spawner backed by `hio::watch`.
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
      tx_byte_cnt: Cell::new(0),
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
      rx: Mutex::new(evt_rx),
      closed: false,
      _slave_hold: slave_hold,
    })
  }
}

pub(super) struct ImpSession {
  shared: Rc<PtyShared>,
  rx: Mutex<AsyncRx<mpsc::Ring<PtyEvent>>>,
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
      let rem = data.len() - off;
      let mut queue = self.shared.tx_queue.borrow_mut();
      // Bounded queue: under a stalled child, evict the oldest keystrokes so the newest input
      // still reaches it instead of failing the whole write and losing the tail.
      let mut byte_cnt = self.shared.tx_byte_cnt.get();
      let mut dropped = 0usize;
      while byte_cnt.saturating_add(rem) > MAX_TX_QUEUE_BYTE {
        let Some(front) = queue.pop_front() else {
          break;
        };
        byte_cnt = byte_cnt.saturating_sub(front.len());
        dropped = dropped.saturating_add(front.len());
      }
      if dropped > 0 {
        log::debug!("bbb pty: evicted {dropped} stale queued bytes under backpressure");
      }
      if byte_cnt.saturating_add(rem) > MAX_TX_QUEUE_BYTE {
        self.shared.tx_byte_cnt.set(byte_cnt);
        return Err(Error::Backpressure);
      }
      queue.push_back(Bytes::copy_from_slice(&data[off..]));
      self.shared.tx_byte_cnt.set(byte_cnt + rem);
      drop(queue);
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
    self.rx.lock().await.recv().await.ok()
  }

  pub(super) fn try_recv(&self) -> Option<PtyEvent> {
    self.rx.try_lock().ok().and_then(|rx| rx.try_recv().ok())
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

enum DrainRes {
  Continue,
  Eof,
}

async fn drain_pty_reads(
  fd: RawFd,
  read_buf: &mut BytesMut,
  shared: &PtyShared,
  evt_tx: &MAsyncTx<mpsc::Ring<PtyEvent>>,
) -> DrainRes {
  loop {
    read_buf.reserve(READ_CHUNK);
    let spare = read_buf.spare_capacity_mut();
    // SAFETY: non-blocking read directly into uninitialized spare capacity of task-owned `BytesMut`.
    let n = unsafe { read(fd, spare.as_mut_ptr().cast::<c_void>(), READ_CHUNK) };
    if n > 0 {
      // SAFETY: `read(2)` initialized exactly `n` bytes (`0 < n <= READ_CHUNK <= spare.len()`).
      unsafe { read_buf.advance_mut(n as usize) };
      let evt = PtyEvent::Output(read_buf.split().freeze());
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

async fn wait_child_exit(shared: &PtyShared) -> i32 {
  loop {
    let notified = shared.exit_notify.notified();
    if let Some(code) = shared.child_exit.get() {
      return code;
    }
    notified.await;
  }
}

async fn wait_child_exit_bounded(shared: &PtyShared, dur: Duration) -> Option<i32> {
  timeout(dur, wait_child_exit(shared)).await.ok()
}

async fn pty_io_task(
  master_fd: OwnedFd,
  shared: Rc<PtyShared>,
  evt_tx: MAsyncTx<mpsc::Ring<PtyEvent>>,
  slave_held: bool,
) {
  let fd = master_fd.as_raw_fd();
  let mut read_buf = BytesMut::with_capacity(READ_CHUNK * 2);
  let mut eof = false;

  while !shared.stop.is_aborted() && !eof {
    let _ = flush_fd_queue(fd, &shared.tx_queue, &shared.tx_byte_cnt);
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
    let io_or_tx = select(wait_raw_fd(fd, kind), shared.tx_notify.notified());
    match select(
      shared.stop.aborted(),
      select(wait_child_exit(&shared), io_or_tx),
    )
    .await
    {
      Either::Left(()) => break,
      Either::Right(Either::Left(_)) => {
        continue;
      }
      Either::Right(Either::Right(Either::Left(Ok(ready)))) => {
        if ready.writable {
          let _ = flush_fd_queue(fd, &shared.tx_queue, &shared.tx_byte_cnt);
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
