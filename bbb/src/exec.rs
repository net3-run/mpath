#[cfg(unix)]
use std::io::Error as IoError;
use std::{
  env,
  io::{Read, Write},
  process::{Child, Command, Stdio},
  sync::mpsc::{Sender, channel},
  thread,
};

use bytes::Bytes;
use qio::chan::{AsyncRx, MTx, mpsc};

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

enum StdinCmd {
  Data(Vec<u8>),
  Eof,
}

/// Non-interactive one-shot child runner (`ssh host cmd` style) with separate stdout/stderr.
pub struct ExecSession {
  pid: u32,
  in_tx: Option<Sender<StdinCmd>>,
  rx: AsyncRx<mpsc::Ring<ExecEvent>>,
  closed: bool,
}

impl ExecSession {
  /// Spawns `cmd_li` via the local platform shell using piped stdin/stdout/stderr.
  pub fn spawn(cmd_li: &[String]) -> Result<Self> {
    let mut cmd = build_exec_command(cmd_li);
    cmd
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped());

    #[cfg(unix)]
    {
      use std::os::unix::process::CommandExt;
      // Put each child in its own process group so timeout cleanup kills subprocesses cleanly.
      // SAFETY: `setpgid(0, 0)` is async-signal-safe before exec.
      unsafe {
        cmd.pre_exec(|| {
          if libc::setpgid(0, 0) < 0 {
            return Err(IoError::last_os_error());
          }
          Ok(())
        });
      }
    }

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
    // SAFETY: kills the dedicated child process group created in `pre_exec`.
    unsafe {
      let pgid = self.pid as libc::pid_t;
      if pgid > 0 {
        let _ = libc::kill(-pgid, libc::SIGKILL);
        let _ = libc::kill(pgid, libc::SIGKILL);
      }
    }
    #[cfg(windows)]
    {
      use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess},
      };
      // SAFETY: open child process handle strictly to terminate on timeout cleanup.
      unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, self.pid);
        if !h.is_null() {
          let _ = TerminateProcess(h, 1);
          let _ = CloseHandle(h);
        }
      }
    }
  }
}

impl Drop for ExecSession {
  fn drop(&mut self) {
    self.close_stdin();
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
