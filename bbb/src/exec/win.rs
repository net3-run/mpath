use std::{
  cell::RefCell,
  env,
  io::{Read, Write},
  process::{Child, Command, Stdio},
  sync::mpsc::channel,
  thread,
};

use bytes::Bytes;
use hio::{
  chan::{MTx, mpsc},
  proc::{ProcSignal, ProcSpawnDriver},
  rt::current_driver,
  sync::Mutex,
};

use super::{EVT_CAP, ExecEvent, ExecSession, READ_CHUNK};
use crate::{Error, Result, ps_encoded_cmd};

pub(super) enum StdinCmd {
  Data(Vec<u8>),
  Eof,
}

impl ExecSession {
  pub(super) fn spawn_win(cmd_li: &[String]) -> Result<Self> {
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
    let Some(ref tx) = self.in_tx else {
      return Err(Error::Closed);
    };
    tx.send(StdinCmd::Data(data.to_vec()))
      .map_err(|_| Error::Closed)
  }

  /// Closes child stdin pipe cleanly (propagating EOF to command).
  pub fn close_stdin(&mut self) {
    if let Some(tx) = self.in_tx.take() {
      let _ = tx.send(StdinCmd::Eof);
    }
  }

  /// Bytes of stdin still queued behind a child that has not read them yet.
  #[must_use]
  pub fn stdin_backlog_byte(&self) -> usize {
    0
  }

  /// Force-terminates the running command process.
  pub fn terminate(&mut self) {
    if self.closed {
      return;
    }
    self.closed = true;
    self.close_stdin();
    let _ = current_driver().proc_kill(self.pid, ProcSignal::Kill);
  }
}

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
      "-EncodedCommand",
      &ps_encoded_cmd(&cmd_li.join(" ")),
    ]);
    cmd
  } else {
    let shell = env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_string());
    let mut cmd = Command::new(shell);
    cmd.args(["/C", &cmd_li.join(" ")]);
    cmd
  }
}

fn find_win_bin(bin: &str) -> bool {
  env::var_os("PATH").is_some_and(|p| env::split_paths(&p).any(|d| d.join(bin).is_file()))
}
