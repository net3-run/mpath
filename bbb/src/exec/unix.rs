use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  env,
  io::Error as IoError,
  os::{
    fd::{AsRawFd, OwnedFd, RawFd},
    unix::process::CommandExt,
  },
  process::{Command, Stdio},
  rc::Rc,
};

use bytes::{BufMut, Bytes, BytesMut};
use hio::{
  Either,
  chan::{MAsyncTx, OneshotTx, mpsc, oneshot},
  join,
  proc::{ProcSignal, ProcSpawnDriver},
  rt::current_driver,
  select, spawn_local,
  sync::{AbortSource, Mutex, Notify},
  watch::{ProcExitStatus, RawPollKind, wait_proc_exit, wait_raw_fd},
};
use libc::{EAGAIN, EINTR, EWOULDBLOCK, SIGKILL, c_void, kill, pid_t, read, setpgid, write};

use super::{EVT_CAP, ExecEvent, ExecSession, MAX_STDIN_QUEUE_BYTE, READ_CHUNK};
use crate::{
  Error, Result,
  batch::{FlushOutcome, flush_fd_queue},
  tty::set_nonblock_cloexec,
};

pub(super) struct ExecStdinShared {
  fd: Cell<RawFd>,
  queue: RefCell<VecDeque<Bytes>>,
  queued_byte_cnt: Cell<usize>,
  eof: Cell<bool>,
  notify: Notify,
  stop: AbortSource,
}

impl ExecSession {
  pub(super) fn spawn_unix(cmd_li: &[String]) -> Result<Self> {
    let mut cmd = build_exec_command(cmd_li);
    cmd
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped());

    // Put each child in its own process group so timeout cleanup kills subprocesses cleanly.
    // SAFETY: `setpgid(0, 0)` is async-signal-safe before exec.
    unsafe {
      cmd.pre_exec(|| {
        if setpgid(0, 0) < 0 {
          return Err(IoError::last_os_error());
        }
        Ok(())
      });
    }

    let mut child = cmd.spawn()?;
    let pid = child.id();
    let child_stdin = child.stdin.take().map(OwnedFd::from);
    let child_stdout = child.stdout.take().map(OwnedFd::from);
    let child_stderr = child.stderr.take().map(OwnedFd::from);
    for fd in [&child_stdin, &child_stdout, &child_stderr]
      .into_iter()
      .flatten()
    {
      set_nonblock_cloexec(fd.as_raw_fd());
    }

    let (evt_tx, evt_rx) = mpsc::bounded_async(EVT_CAP);
    let child_done = Rc::new(Cell::new(false));
    let (exit_tx, exit_rx) = oneshot::channel::<i32>();
    let done_flag = Rc::clone(&child_done);
    spawn_local(async move {
      let code = match wait_proc_exit(pid).await {
        Ok(ProcExitStatus::Exited(c)) => c,
        Ok(ProcExitStatus::Signaled(s)) => 128 + s,
        Err(_) => 1,
      };
      done_flag.set(true);
      let _ = exit_tx.send(code);
    })
    .detach();

    let stdin = Rc::new(ExecStdinShared {
      fd: Cell::new(child_stdin.as_ref().map_or(-1, AsRawFd::as_raw_fd)),
      queue: RefCell::new(VecDeque::new()),
      queued_byte_cnt: Cell::new(0),
      eof: Cell::new(child_stdin.is_none()),
      notify: Notify::new(),
      stop: AbortSource::new(),
    });
    if let Some(stdin_fd) = child_stdin {
      spawn_local(pipe_write_task(stdin_fd, Rc::clone(&stdin))).detach();
    }

    let (out_done_tx, out_done_rx) = oneshot::channel::<()>();
    let (err_done_tx, err_done_rx) = oneshot::channel::<()>();
    if let Some(out_fd) = child_stdout {
      spawn_local(pipe_read_task(out_fd, true, evt_tx.clone(), out_done_tx)).detach();
    } else {
      let _ = out_done_tx.send(());
    }
    if let Some(err_fd) = child_stderr {
      spawn_local(pipe_read_task(err_fd, false, evt_tx.clone(), err_done_tx)).detach();
    } else {
      let _ = err_done_tx.send(());
    }

    spawn_local(async move {
      let ((..), exit_res) = join(join(out_done_rx, err_done_rx), exit_rx).await;
      let code = exit_res.unwrap_or(1);
      let _ = evt_tx.send(ExecEvent::Exit(code)).await;
    })
    .detach();

    Ok(Self {
      pid,
      stdin,
      child_done,
      rx: Mutex::new(evt_rx),
      closed: false,
    })
  }

  /// Writes bytes to child stdin.
  pub fn write_stdin(&mut self, data: &[u8]) -> Result<()> {
    if self.closed {
      return Err(Error::Closed);
    }
    if data.is_empty() {
      return Ok(());
    }
    if self.stdin.eof.get() {
      return Err(Error::Closed);
    }
    let fd = self.stdin.fd.get();
    if fd < 0 {
      return Err(Error::Closed);
    }
    let mut off = 0usize;
    if self.stdin.queue.borrow().is_empty() {
      while off < data.len() {
        // SAFETY: fast-path non-blocking write into owned child stdin pipe fd.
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
          self.stdin.eof.set(true);
          return Err(Error::Io(IoError::from_raw_os_error(code)));
        }
      }
    }
    if off < data.len() {
      let rem = data.len() - off;
      if self.stdin.queued_byte_cnt.get().saturating_add(rem) > MAX_STDIN_QUEUE_BYTE {
        return Err(Error::Backpressure);
      }
      self
        .stdin
        .queued_byte_cnt
        .set(self.stdin.queued_byte_cnt.get() + rem);
      self
        .stdin
        .queue
        .borrow_mut()
        .push_back(Bytes::copy_from_slice(&data[off..]));
      self.stdin.notify.notify_one();
    }
    Ok(())
  }

  /// Closes child stdin pipe cleanly (propagating EOF to command).
  pub fn close_stdin(&mut self) {
    self.stdin.eof.set(true);
    self.stdin.notify.notify_one();
  }

  /// Bytes of stdin still queued behind a child that has not read them yet.
  #[must_use]
  pub fn stdin_backlog_byte(&self) -> usize {
    self.stdin.queued_byte_cnt.get()
  }

  /// Force-terminates the running command process.
  pub fn terminate(&mut self) {
    if self.closed {
      return;
    }
    self.closed = true;
    self.close_stdin();
    self.stdin.stop.abort();
    if !self.child_done.get() {
      // SAFETY: kills the dedicated child process group created in `pre_exec`.
      unsafe {
        let pgid = self.pid as pid_t;
        if pgid > 0 {
          let _ = kill(-pgid, SIGKILL);
        }
      }
      let _ = current_driver().proc_kill(self.pid, ProcSignal::Kill);
    }
  }
}

async fn pipe_write_task(stdin_fd: OwnedFd, shared: Rc<ExecStdinShared>) {
  let fd = stdin_fd.as_raw_fd();
  loop {
    if shared.stop.is_aborted()
      || flush_fd_queue(fd, &shared.queue, &shared.queued_byte_cnt) == FlushOutcome::Failed
    {
      break;
    }
    if shared.queue.borrow().is_empty() {
      if shared.eof.get() {
        break;
      }
      match select(shared.stop.aborted(), shared.notify.notified()).await {
        Either::Left(()) => break,
        Either::Right(()) => continue,
      }
    }
    match select(shared.stop.aborted(), wait_raw_fd(fd, RawPollKind::Write)).await {
      Either::Left(()) => break,
      Either::Right(Ok(ready)) => {
        if ready.err || ready.hup {
          break;
        }
      }
      Either::Right(Err(_)) => break,
    }
  }
  shared.fd.set(-1);
  drop(stdin_fd);
}

async fn pipe_read_task(
  pipe_fd: OwnedFd,
  is_stdout: bool,
  evt_tx: MAsyncTx<mpsc::Ring<ExecEvent>>,
  done_tx: OneshotTx<()>,
) {
  let fd = pipe_fd.as_raw_fd();
  let mut buf = BytesMut::with_capacity(READ_CHUNK * 2);
  let mut eof = false;
  while !eof {
    match wait_raw_fd(fd, RawPollKind::Read).await {
      Ok(_) => loop {
        buf.reserve(READ_CHUNK);
        let spare = buf.spare_capacity_mut();
        // SAFETY: non-blocking read directly into uninitialized spare capacity of task-owned `BytesMut`.
        let n = unsafe { read(fd, spare.as_mut_ptr().cast::<c_void>(), READ_CHUNK) };
        if n > 0 {
          // SAFETY: `read(2)` initialized exactly `n` bytes (`0 < n <= READ_CHUNK <= spare.len()`).
          unsafe { buf.advance_mut(n as usize) };
          let slice = buf.split().freeze();
          let evt = if is_stdout {
            ExecEvent::Stdout(slice)
          } else {
            ExecEvent::Stderr(slice)
          };
          if evt_tx.send(evt).await.is_err() {
            eof = true;
            break;
          }
        } else if n == 0 {
          eof = true;
          break;
        } else {
          let code = IoError::last_os_error().raw_os_error().unwrap_or(0);
          if code == EINTR {
            continue;
          }
          if code == EAGAIN || code == EWOULDBLOCK {
            break;
          }
          eof = true;
          break;
        }
      },
      Err(_) => break,
    }
  }
  drop(pipe_fd);
  let _ = done_tx.send(());
}

fn build_exec_command(cmd_li: &[String]) -> Command {
  let shell = if cmd_li.is_empty() {
    env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string())
  } else {
    "/bin/sh".to_string()
  };
  let mut cmd = Command::new(shell);
  if !cmd_li.is_empty() {
    cmd.arg("-c").arg(cmd_li.join(" "));
  }
  cmd
}
