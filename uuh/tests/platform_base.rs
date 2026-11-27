use std::{
  cell::{Cell, RefCell},
  env, fs,
  path::{Path, PathBuf},
  process::{self, Command},
  rc::Rc,
  thread,
  time::{Duration, Instant},
};

use aok::{OK, Result};
use ctor::ctor;
use qio::{Runtime, spawn_local, sync::Notify};
use uuh::{
  exec::{ExecEvent, ExecSession},
  ipc::{IpcReq, IpcResp, ensure_daemon_connected_with_exe, recv_ipc, send_ipc},
  pty::{PtyEvent, PtyReactor, PtySpec},
};

#[ctor(unsafe)]
fn init() {
  log_init::init();
}

fn locate_uuh_bin() -> Result<PathBuf> {
  if let Some(p) = option_env!("CARGO_BIN_EXE_uuh") {
    let pb = PathBuf::from(p);
    if pb.is_file() {
      return Ok(pb);
    }
  }
  let cur = env::current_exe()?;
  let dir = cur.parent().expect("test binary parent dir");
  let candidate = dir.join(if cfg!(windows) { "uuh.exe" } else { "uuh" });
  if candidate.is_file() {
    return Ok(candidate);
  }
  let target_parent = dir.parent().unwrap_or(dir);
  let alt = target_parent.join(if cfg!(windows) { "uuh.exe" } else { "uuh" });
  if alt.is_file() {
    return Ok(alt);
  }
  let status = Command::new("cargo")
    .args(["build", "-p", "uuh", "--bin", "uuh"])
    .status()?;
  assert!(status.success(), "cargo build -p uuh --bin uuh");
  assert!(alt.is_file(), "expected binary at {}", alt.display());
  Ok(alt)
}

#[test]
fn pty_spawn_resize_output_and_exit_code() -> Result<()> {
  Runtime::new()?.block_on(async {
    let reactor = PtyReactor::new()?;
    let cmd_li = vec![if cfg!(windows) {
      "Write-Output 'pty-ok'; exit 7".to_string()
    } else {
      "stty size; echo pty-ok; exit 7".to_string()
    }];
    let mut pty = reactor.spawn(&PtySpec {
      col_cnt: 92,
      row_cnt: 31,
      term: "xterm-256color",
      cmd_li: &cmd_li,
    })?;
    pty.resize(110, 40)?;

    let mut out = Vec::new();
    let mut exit_code = None;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
      match pty.recv().await {
        Some(PtyEvent::Output(chunk)) => out.extend_from_slice(&chunk),
        Some(PtyEvent::Exit(code)) => {
          exit_code = Some(code);
          break;
        }
        None => break,
      }
    }
    let text = String::from_utf8_lossy(&out);
    assert!(
      text.contains("pty-ok"),
      "pty output missing marker: {text:?}"
    );
    #[cfg(unix)]
    assert!(
      text.contains("31 92") || text.contains("40 110"),
      "stty size missing expected dimensions: {text:?}"
    );
    assert_eq!(exit_code, Some(7));
    OK
  })
}

#[test]
fn exec_session_piped_stdin_stdout_stderr_and_exit() -> Result<()> {
  Runtime::new()?.block_on(async {
    let cmd_li = if cfg!(windows) {
      vec![
        "[Console]::Out.Write('hello-out'); [Console]::Error.Write('hello-err'); exit 42"
          .to_string(),
      ]
    } else {
      vec!["cat; echo err-line >&2; exit 42".to_string()]
    };
    let mut sess = ExecSession::spawn(&cmd_li)?;
    if cfg!(unix) {
      sess.write_stdin(b"stdin-payload\n")?;
      sess.close_stdin();
    } else {
      sess.close_stdin();
    }

    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut code_opt = None;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
      match sess.recv().await {
        Some(ExecEvent::Stdout(b)) => out.extend_from_slice(&b),
        Some(ExecEvent::Stderr(b)) => err.extend_from_slice(&b),
        Some(ExecEvent::Exit(c)) => {
          code_opt = Some(c);
          break;
        }
        None => break,
      }
    }
    let out_str = String::from_utf8_lossy(&out);
    let err_str = String::from_utf8_lossy(&err);
    if cfg!(unix) {
      assert_eq!(out_str, "stdin-payload\n");
      assert_eq!(err_str, "err-line\n");
    } else {
      assert!(out_str.contains("hello-out"), "{out_str:?}");
      assert!(err_str.contains("hello-err"), "{err_str:?}");
    }
    assert_eq!(code_opt, Some(42));
    OK
  })
}

#[test]
fn concurrent_5way_ipc_spawns_single_daemon() -> Result<()> {
  let uuh_bin = locate_uuh_bin()?;
  let temp_dir = env::temp_dir().join(format!("uuh-ipc-test-{}", process::id()));
  let _ = fs::remove_dir_all(&temp_dir);
  fs::create_dir_all(&temp_dir)?;
  let sock_path = temp_dir.join("daemon.sock");

  let res = Runtime::new()?.block_on(async {
    let pid_li = Rc::new(RefCell::new(Vec::new()));
    let done = Rc::new(Cell::new(0usize));
    let notify = Rc::new(Notify::new());

    for _ in 0..5 {
      let bin_c = uuh_bin.clone();
      let sock_c = sock_path.clone();
      let pid_c = Rc::clone(&pid_li);
      let done_c = Rc::clone(&done);
      let wake_c = Rc::clone(&notify);
      spawn_local(async move {
        let extra = vec!["--daemon-idle".to_string(), "1".to_string()];
        let conn = ensure_daemon_connected_with_exe(&bin_c, &sock_c, &extra).await;
        if let Ok(mut stream) = conn
          && send_ipc(&mut stream, &IpcReq::Ping).await.is_ok()
          && let Ok(IpcResp::Pong { pid }) = recv_ipc(&mut stream).await
        {
          pid_c.borrow_mut().push(pid);
        }
        done_c.set(done_c.get() + 1);
        wake_c.notify_one();
      })
      .detach();
    }

    while done.get() < 5 {
      notify.notified().await;
    }

    let got_pid_li = pid_li.borrow().clone();
    assert_eq!(got_pid_li.len(), 5);
    let first = got_pid_li[0];
    assert!(
      got_pid_li.iter().all(|&p| p == first),
      "expected single daemon pid, got {got_pid_li:?}"
    );
    let _: &Path = &sock_path;
    OK
  });

  // Give test ping daemon 1s idle exit to unlink sock cleanly, then clean temp dir.
  thread::sleep(Duration::from_millis(1200));
  let _ = fs::remove_dir_all(&temp_dir);
  res
}
