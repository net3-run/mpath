#[cfg(unix)]
use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  io::Error as IoError,
  os::{
    fd::{AsRawFd, OwnedFd, RawFd},
    unix::process::CommandExt,
  },
  rc::Rc,
};
use std::{
  env,
  process::{Command, Stdio},
};
#[cfg(windows)]
use std::{
  io::{Read, Write},
  process::Child,
  sync::mpsc::{Sender, channel},
  thread,
};

#[cfg(unix)]
use bytes::Buf;
use bytes::Bytes;
#[cfg(unix)]
use libc::{
  EAGAIN, EINTR, EWOULDBLOCK, F_GETFD, F_GETFL, F_SETFD, F_SETFL, FD_CLOEXEC, O_NONBLOCK, SIGKILL,
  c_void, fcntl, kill, pid_t, read, setpgid, write,
};
#[cfg(windows)]
use qio::chan::MTx;
#[cfg(unix)]
use qio::{
  Either,
  chan::{OneshotTx, oneshot},
  join, select, spawn_local,
  sync::{AbortSource, Notify},
  watch::{ProcExitStatus, RawPollKind, wait_proc_exit, wait_raw_fd},
};
use qio::{
  chan::{AsyncRx, MAsyncTx, mpsc},
  proc::{ProcSignal, ProcSpawnDriver},
  rt::current_driver,
};

use crate::{Error, Result};

const EVT_CAP: usize = 256;
const READ_CHUNK: usize = 16 * 1024;

/// Event produced asynchronously by a spawned non-interactive child command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecEvent {
  Stdout(Bytes),
  Stderr(Bytes),
  Exit(i32),
}

#[cfg(windows)]
enum StdinCmd {
  Data(Vec<u8>),
  Eof,
}

#[cfg(unix)]
struct ExecStdinShared {
  fd: Cell<RawFd>,
  queue: RefCell<VecDeque<Bytes>>,
  eof: Cell<bool>,
  notify: Notify,
  stop: AbortSource,
}

/// Non-interactive one-shot child runner (`ssh host cmd` style) with separate stdout/stderr.
pub struct ExecSession {
  pid: u32,
  #[cfg(unix)]
  stdin: Rc<ExecStdinShared>,
  #[cfg(unix)]
  child_done: Rc<Cell<bool>>,
  #[cfg(windows)]
  in_tx: Option<Sender<StdinCmd>>,
  rx: AsyncRx<mpsc::Ring<ExecEvent>>,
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

  #[cfg(unix)]
  fn spawn_unix(cmd_li: &[String]) -> Result<Self> {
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
      rx: evt_rx,
      closed: false,
    })
  }

  #[cfg(windows)]
  fn spawn_win(cmd_li: &[String]) -> Result<Self> {
    let mut cmd = build_exec_command(cmd_li);
    cmd
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped());

    let mut child = cmd.spawn()?;
    let pid = child.id();
    let child_stdin = child.stdin.take();
    let child_stdout = child.stdout.take();
    let child_stderr = child.stderr.take();

    let (evt_tx, evt_rx) = mpsc::bounded_block_async(EVT_CAP);
    let (in_tx, in_rx) = channel::<StdinCmd>();

    thread::Builder::new()
      .name("bbb-exec-in".into())
      .spawn(move || {
        let Some(mut stdin) = child_stdin else {
          return;
        };
        while let Ok(msg) = in_rx.recv() {
          match msg {
            StdinCmd::Data(buf) => {
              if stdin.write_all(&buf).is_err() || stdin.flush().is_err() {
                break;
              }
            }
            StdinCmd::Eof => break,
          }
        }
        drop(stdin);
      })
      .map_err(Error::Io)?;

    let out_handle = spawn_pipe_reader(child_stdout, evt_tx.clone(), true)?;
    let err_handle = spawn_pipe_reader(child_stderr, evt_tx.clone(), false)?;

    thread::Builder::new()
      .name("bbb-exec-reap".into())
      .spawn(move || {
        reap_exec_child(child, out_handle, err_handle, evt_tx);
      })
      .map_err(Error::Io)?;

    Ok(Self {
      pid,
      in_tx: Some(in_tx),
      rx: evt_rx,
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
    #[cfg(unix)]
    {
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
        self
          .stdin
          .queue
          .borrow_mut()
          .push_back(Bytes::copy_from_slice(&data[off..]));
        self.stdin.notify.notify_one();
      }
      Ok(())
    }
    #[cfg(windows)]
    {
      let Some(ref tx) = self.in_tx else {
        return Err(Error::Closed);
      };
      tx.send(StdinCmd::Data(data.to_vec()))
        .map_err(|_| Error::Closed)
    }
  }

  /// Closes child stdin pipe cleanly (propagating EOF to command).
  pub fn close_stdin(&mut self) {
    #[cfg(unix)]
    {
      self.stdin.eof.set(true);
      self.stdin.notify.notify_one();
    }
    #[cfg(windows)]
    if let Some(tx) = self.in_tx.take() {
      let _ = tx.send(StdinCmd::Eof);
    }
  }

  /// Receives next stdout, stderr, or exit event.
  pub async fn recv(&self) -> Option<ExecEvent> {
    self.rx.recv().await.ok()
  }

  /// Force-terminates the running command process.
  pub fn terminate(&mut self) {
    if self.closed {
      return;
    }
    self.closed = true;
    self.close_stdin();
    #[cfg(unix)]
    {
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
    #[cfg(windows)]
    {
      let _ = current_driver().proc_kill(self.pid, ProcSignal::Kill);
    }
  }
}

impl Drop for ExecSession {
  fn drop(&mut self) {
    self.close_stdin();
  }
}

#[cfg(unix)]
fn set_nonblock_cloexec(fd: RawFd) {
  // SAFETY: setting `O_NONBLOCK` and `FD_CLOEXEC` on freshly spawned pipe descriptor.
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

#[cfg(unix)]
fn flush_pipe_write(fd: RawFd, queue: &RefCell<VecDeque<Bytes>>) -> bool {
  let mut q = queue.borrow_mut();
  while let Some(front) = q.front_mut() {
    if front.is_empty() {
      q.pop_front();
      continue;
    }
    // SAFETY: non-blocking write into task-owned child stdin pipe fd.
    let n = unsafe { write(fd, front.as_ptr().cast::<c_void>(), front.len()) };
    if n > 0 {
      front.advance(n as usize);
      if front.is_empty() {
        q.pop_front();
      }
    } else {
      let code = IoError::last_os_error().raw_os_error().unwrap_or(0);
      if code == EINTR {
        continue;
      }
      if code == EAGAIN || code == EWOULDBLOCK {
        return true;
      }
      q.clear();
      return false;
    }
  }
  true
}

#[cfg(unix)]
async fn pipe_write_task(stdin_fd: OwnedFd, shared: Rc<ExecStdinShared>) {
  let fd = stdin_fd.as_raw_fd();
  loop {
    if shared.stop.is_aborted() || !flush_pipe_write(fd, &shared.queue) {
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

#[cfg(unix)]
async fn pipe_read_task(
  pipe_fd: OwnedFd,
  is_stdout: bool,
  evt_tx: MAsyncTx<mpsc::Ring<ExecEvent>>,
  done_tx: OneshotTx<()>,
) {
  let fd = pipe_fd.as_raw_fd();
  let mut buf = [0u8; READ_CHUNK];
  let mut eof = false;
  while !eof {
    match wait_raw_fd(fd, RawPollKind::Read).await {
      Ok(_) => loop {
        // SAFETY: non-blocking read from task-owned child pipe fd into stack buffer.
        let n = unsafe { read(fd, buf.as_mut_ptr().cast::<c_void>(), buf.len()) };
        if n > 0 {
          let slice = Bytes::copy_from_slice(&buf[..n as usize]);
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

#[cfg(windows)]
fn spawn_pipe_reader<R: Read + Send + 'static>(
  reader_opt: Option<R>,
  tx: MTx<mpsc::Ring<ExecEvent>>,
  is_stdout: bool,
) -> Result<Option<thread::JoinHandle<()>>> {
  let Some(mut reader) = reader_opt else {
    return Ok(None);
  };
  let h = thread::Builder::new()
    .name(
      if is_stdout {
        "bbb-exec-out"
      } else {
        "bbb-exec-err"
      }
      .into(),
    )
    .spawn(move || {
      let mut buf = vec![0u8; READ_CHUNK];
      loop {
        match reader.read(&mut buf) {
          Ok(0) | Err(_) => break,
          Ok(n) => {
            let slice = Bytes::copy_from_slice(&buf[..n]);
            let evt = if is_stdout {
              ExecEvent::Stdout(slice)
            } else {
              ExecEvent::Stderr(slice)
            };
            if tx.send(evt).is_err() {
              break;
            }
          }
        }
      }
    })
    .map_err(Error::Io)?;
  Ok(Some(h))
}

#[cfg(windows)]
fn reap_exec_child(
  mut child: Child,
  out_handle: Option<thread::JoinHandle<()>>,
  err_handle: Option<thread::JoinHandle<()>>,
  tx: MTx<mpsc::Ring<ExecEvent>>,
) {
  if let Some(h) = out_handle {
    let _ = h.join();
  }
  if let Some(h) = err_handle {
    let _ = h.join();
  }
  let code = match child.wait() {
    Ok(status) => status.code().unwrap_or(1),
    Err(_) => 1,
  };
  let _ = tx.send(ExecEvent::Exit(code));
}

fn build_exec_command(cmd_li: &[String]) -> Command {
  #[cfg(unix)]
  {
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
  #[cfg(windows)]
  {
    let ps_opt = ["pwsh.exe", "powershell.exe"]
      .into_iter()
      .find(|bin| find_win_bin(bin));
    if cmd_li.is_empty() {
      let shell = env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_string());
      Command::new(shell)
    } else if let Some(ps) = ps_opt {
      let mut cmd = Command::new(ps);
      cmd.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &cmd_li.join(" "),
      ]);
      cmd
    } else {
      let shell = env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_string());
      let mut cmd = Command::new(shell);
      cmd.args(["/C", &cmd_li.join(" ")]);
      cmd
    }
  }
}

#[cfg(windows)]
fn find_win_bin(bin: &str) -> bool {
  env::var_os("PATH").is_some_and(|p| env::split_paths(&p).any(|d| d.join(bin).is_file()))
}
