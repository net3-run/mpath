#![expect(
  clippy::disallowed_methods,
  reason = "test harness waits for daemon startup"
)]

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
use bbb::{
  exec::{ExecEvent, ExecSession},
  ipc::{IpcReq, IpcResp, ensure_daemon_connected_with_exe, recv_ipc, send_ipc},
  pty::{PtyEvent, PtyReactor, PtySpec},
};
use ctor::ctor;
use hio::{Runtime, spawn_local, sync::Notify, time::timeout};

#[ctor(unsafe)]
fn init() {
  log_init::init();
}

fn locate_bbb_bin() -> Result<PathBuf> {
  if let Some(p) = option_env!("CARGO_BIN_EXE_bbb") {
    let pb = PathBuf::from(p);
    if pb.is_file() {
      return Ok(pb);
    }
  }
  let cur = env::current_exe()?;
  let dir = cur.parent().expect("test binary parent dir");
  let bin_name = if cfg!(windows) { "bbb.exe" } else { "bbb" };
  let candidate = dir.join(bin_name);
  if candidate.is_file() {
    return Ok(candidate);
  }
  let helper_pat = "_cli_helper";
  if let Ok(rd) = fs::read_dir(dir) {
    for entry in rd.flatten() {
      let path = entry.path();
      if path.is_file()
        && path
          .file_name()
          .and_then(|n| n.to_str())
          .is_some_and(|n| n.contains(helper_pat))
      {
        return Ok(path);
      }
    }
  }
  let target_parent = dir.parent().unwrap_or(dir);
  let alt = target_parent.join(bin_name);
  if alt.is_file() {
    return Ok(alt);
  }
  let status = Command::new("cargo")
    .args(["build", "-p", "bbb", "--bin", "bbb"])
    .status()?;
  assert!(status.success(), "cargo build -p bbb --bin bbb");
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
    let wait_dur = if cfg!(windows) {
      Duration::from_secs(15)
    } else {
      Duration::from_secs(5)
    };
    let deadline = Instant::now() + wait_dur;
    loop {
      let Some(remain) = deadline.checked_duration_since(Instant::now()) else {
        let text = String::from_utf8_lossy(&out);
        panic!("pty test timed out waiting for exit; captured: {text:?}");
      };
      match timeout(remain, pty.recv()).await {
        Ok(Some(PtyEvent::Output(chunk))) => {
          if cfg!(windows) && chunk.windows(4).any(|w| w == b"\x1b[6n") {
            let _ = pty.write(b"\x1b[1;1R");
          }
          out.extend_from_slice(&chunk);
        }
        Ok(Some(PtyEvent::Exit(code))) => {
          exit_code = Some(code);
          break;
        }
        Ok(None) => break,
        Err(_) => {
          let text = String::from_utf8_lossy(&out);
          panic!("pty recv timed out waiting for exit; captured: {text:?}");
        }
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
    let wait_dur = if cfg!(windows) {
      Duration::from_secs(15)
    } else {
      Duration::from_secs(5)
    };
    let deadline = Instant::now() + wait_dur;
    loop {
      let Some(remain) = deadline.checked_duration_since(Instant::now()) else {
        panic!(
          "exec test timed out waiting for exit; out={:?} err={:?}",
          String::from_utf8_lossy(&out),
          String::from_utf8_lossy(&err)
        );
      };
      match timeout(remain, sess.recv()).await {
        Ok(Some(ExecEvent::Stdout(b))) => out.extend_from_slice(&b),
        Ok(Some(ExecEvent::Stderr(b))) => err.extend_from_slice(&b),
        Ok(Some(ExecEvent::Exit(c))) => {
          code_opt = Some(c);
          break;
        }
        Ok(None) => break,
        Err(_) => panic!(
          "exec recv timed out waiting for exit; out={:?} err={:?}",
          String::from_utf8_lossy(&out),
          String::from_utf8_lossy(&err)
        ),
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
  let bbb_bin = locate_bbb_bin()?;
  #[cfg(unix)]
  let base = if Path::new("/tmp").is_dir() {
    PathBuf::from("/tmp")
  } else {
    env::temp_dir()
  };
  #[cfg(not(unix))]
  let base = env::temp_dir();
  let temp_dir = base.join(format!("bbb-ipc-{}", process::id()));
  let _ = fs::remove_dir_all(&temp_dir);
  fs::create_dir_all(&temp_dir)?;
  let sock_path = temp_dir.join("s");

  let res = Runtime::new()?.block_on(async {
    let pid_li = Rc::new(RefCell::new(Vec::new()));
    let err_li = Rc::new(RefCell::new(Vec::new()));
    let done = Rc::new(Cell::new(0usize));
    let notify = Rc::new(Notify::new());

    for _ in 0..5 {
      let bin_c = bbb_bin.clone();
      let sock_c = sock_path.clone();
      let pid_c = Rc::clone(&pid_li);
      let err_c = Rc::clone(&err_li);
      let done_c = Rc::clone(&done);
      let wake_c = Rc::clone(&notify);
      spawn_local(async move {
        let extra = vec!["--daemon-idle".to_string(), "1".to_string()];
        match ensure_daemon_connected_with_exe(&bin_c, &sock_c, &extra).await {
          Ok(mut stream) => {
            if let Err(e) = send_ipc(&mut stream, &IpcReq::Ping).await {
              err_c.borrow_mut().push(format!("send_ipc: {e}"));
            } else {
              match recv_ipc(&mut stream).await {
                Ok(IpcResp::Pong { pid }) => pid_c.borrow_mut().push(pid),
                Ok(other) => err_c
                  .borrow_mut()
                  .push(format!("unexpected resp: {other:?}")),
                Err(e) => err_c.borrow_mut().push(format!("recv_ipc: {e}")),
              }
            }
          }
          Err(e) => err_c.borrow_mut().push(format!("connect: {e}")),
        }
        done_c.set(done_c.get() + 1);
        wake_c.notify_one();
      })
      .detach();
    }

    let deadline = Instant::now() + Duration::from_secs(15);
    while done.get() < 5 {
      let Some(remain) = deadline.checked_duration_since(Instant::now()) else {
        panic!(
          "concurrent_5way_ipc timed out; done={} pids={:?} errs={:?}",
          done.get(),
          pid_li.borrow(),
          err_li.borrow()
        );
      };
      if timeout(remain, notify.notified()).await.is_err() {
        panic!(
          "concurrent_5way_ipc notify timed out; done={} pids={:?} errs={:?}",
          done.get(),
          pid_li.borrow(),
          err_li.borrow()
        );
      }
    }

    let err_li = err_li.borrow();
    assert!(err_li.is_empty(), "5way ipc errors: {err_li:?}");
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

#[test]
fn cli_schema_and_ssh_compatible_modes() -> Result<()> {
  use bbb::cli::{CliMode, build_cli, parse_matches};
  use clap_args::clap::Command as ClapCommand;

  let cmd = build_cli(ClapCommand::new("bbb"));
  cmd.clone().debug_assert();

  let m_daemon = cmd
    .clone()
    .try_get_matches_from(["bbb", "--daemon", "--ports", "2"])?;
  assert!(matches!(
    parse_matches(&m_daemon)?,
    CliMode::Daemon { port_cnt: 2, .. }
  ));

  let m_interactive = cmd.clone().try_get_matches_from(["bbb", "6t"])?;
  assert!(matches!(
    parse_matches(&m_interactive)?,
    CliMode::Ssh {
      host,
      force_tty: false,
      disable_tty: false,
      cmd_li,
      ..
    } if host == "6t" && cmd_li.is_empty()
  ));

  let m_exec = cmd
    .clone()
    .try_get_matches_from(["bbb", "6t", "ls", "-la"])?;
  assert!(matches!(
    parse_matches(&m_exec)?,
    CliMode::Ssh { host, cmd_li, .. }
      if host == "6t" && cmd_li == ["ls".to_string(), "-la".to_string()]
  ));

  let m_tty = cmd
    .clone()
    .try_get_matches_from(["bbb", "-t", "6t", "top"])?;
  assert!(matches!(
    parse_matches(&m_tty)?,
    CliMode::Ssh {
      force_tty: true,
      cmd_li,
      ..
    } if cmd_li == ["top".to_string()]
  ));

  let m_notty = cmd.clone().try_get_matches_from(["bbb", "-T", "6t"])?;
  assert!(matches!(
    parse_matches(&m_notty)?,
    CliMode::Ssh {
      disable_tty: true,
      ..
    }
  ));

  let m_direct = cmd.try_get_matches_from([
    "bbb",
    "--direct",
    "127.0.0.1:9000",
    "--uuid",
    "000102030405060708090a0b0c0d0e0f",
    "echo",
    "hi",
  ])?;
  assert!(matches!(
    parse_matches(&m_direct)?,
    CliMode::Direct { cmd_li, .. } if cmd_li == ["echo".to_string(), "hi".to_string()]
  ));
  OK
}

#[cfg(unix)]
#[test]
fn pty_stuck_child_does_not_block_sibling_session_or_terminate() -> Result<()> {
  Runtime::new()?.block_on(async {
    let reactor = PtyReactor::new()?;
    let stuck_cmd = vec!["trap '' HUP; exec </dev/null >/dev/null 2>&1; sleep 30".to_string()];
    let mut pty_a = reactor.spawn(&PtySpec {
      col_cnt: 80,
      row_cnt: 24,
      term: "xterm-256color",
      cmd_li: &stuck_cmd,
    })?;

    let fast_cmd = vec!["echo fast-sibling-ok; exit 0".to_string()];
    let pty_b = reactor.spawn(&PtySpec {
      col_cnt: 80,
      row_cnt: 24,
      term: "xterm-256color",
      cmd_li: &fast_cmd,
    })?;

    let mut out_b = Vec::new();
    let mut code_b = None;
    let deadline_b = Instant::now() + Duration::from_secs(1);
    while let Some(rem) = deadline_b.checked_duration_since(Instant::now()) {
      match timeout(rem, pty_b.recv()).await {
        Ok(Some(PtyEvent::Output(chunk))) => out_b.extend_from_slice(&chunk),
        Ok(Some(PtyEvent::Exit(code))) => {
          code_b = Some(code);
          break;
        }
        Ok(None) => break,
        Err(_) => panic!("sibling pty session B stalled behind session A"),
      }
    }
    let text_b = String::from_utf8_lossy(&out_b);
    assert!(
      text_b.contains("fast-sibling-ok"),
      "unexpected sibling output: {text_b:?}"
    );
    assert_eq!(code_b, Some(0));

    let t_term = Instant::now();
    pty_a.terminate();
    assert!(
      t_term.elapsed() < Duration::from_millis(100),
      "terminate() blocked for {:?}",
      t_term.elapsed()
    );
    OK
  })
}

#[test]
fn parse_uuid_hex_handles_hyphens_and_rejects_non_ascii() -> Result<()> {
  use bbb::cli::{encode_uuid_hex, parse_uuid_hex};

  let raw = "00010203-0405-0607-0809-0a0b0c0d0e0f";
  let parsed = parse_uuid_hex(raw)?;
  assert_eq!(encode_uuid_hex(&parsed), "000102030405060708090a0b0c0d0e0f");

  // 16 two-byte UTF-8 chars equal 32 bytes; must fail cleanly without panicking.
  let non_ascii_32b = "é".repeat(16);
  assert_eq!(non_ascii_32b.len(), 32);
  assert!(parse_uuid_hex(&non_ascii_32b).is_err());
  assert!(parse_uuid_hex("0011").is_err());
  assert!(parse_uuid_hex(&"0".repeat(34)).is_err());
  OK
}
