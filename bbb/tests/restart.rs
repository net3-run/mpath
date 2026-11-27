//! Restart/bootstrap regression tests: daemon stop+relaunch, pid-file safety, wire versioning.

use std::{
  env, fs,
  path::{Path, PathBuf},
  process::{self, Child, Command, Stdio},
  thread,
  time::{Duration, Instant},
};

use aok::{OK, Result, anyhow};
use bbb::{
  Error,
  ipc::{daemon_pid_path, ping_daemon_pid, read_daemon_pid, stop_daemon},
  proto::{BbbSetupAck, PROTO_VER, decode_vered, encode_vered},
};
use mpath_codec::{Error as MpathCodecError, Reader};
use qio::Runtime;

struct TempDir(PathBuf);

impl TempDir {
  fn new(label: &str) -> Result<Self> {
    let dir = env::temp_dir().join(format!("bbb-restart-{label}-{}", process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir)?;
    Ok(Self(dir))
  }

  fn path(&self) -> &Path {
    &self.0
  }
}

impl Drop for TempDir {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.0);
  }
}

fn locate_bbb_bin() -> Result<PathBuf> {
  if let Some(p) = option_env!("CARGO_BIN_EXE_bbb") {
    let pb = PathBuf::from(p);
    if pb.is_file() {
      return Ok(pb);
    }
  }
  let cur = env::current_exe()?;
  let dir = cur
    .parent()
    .ok_or_else(|| anyhow!("test binary {} has no parent dir", cur.display()))?;
  let candidate = dir.join(if cfg!(windows) { "bbb.exe" } else { "bbb" });
  if candidate.is_file() {
    return Ok(candidate);
  }
  Err(anyhow!("bbb binary not found next to {}", cur.display()))
}

fn run_restart_cli(bin: &Path, sock: &Path) -> Result<String> {
  let out = Command::new(bin)
    .arg("--restart")
    .arg("--sock")
    .arg(sock)
    .args(["--ports", "1", "--daemon-idle", "60"])
    .output()?;
  if !out.status.success() {
    return Err(anyhow!(
      "bbb --restart failed ({}): {}",
      out.status,
      String::from_utf8_lossy(&out.stderr).trim()
    ));
  }
  Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn wait_pid(sock: &Path, dur: Duration) -> Result<u32> {
  let rt = Runtime::new()?;
  let deadline = Instant::now() + dur;
  while Instant::now() < deadline {
    if let Some(pid) = rt.block_on(ping_daemon_pid(sock)) {
      return Ok(pid);
    }
    thread::sleep(Duration::from_millis(20));
  }
  Err(anyhow!("daemon did not answer on {}", sock.display()))
}

fn wait_child_exit(child: &mut Child, dur: Duration) -> Result<()> {
  let deadline = Instant::now() + dur;
  while Instant::now() < deadline {
    if child.try_wait()?.is_some() {
      return OK;
    }
    thread::sleep(Duration::from_millis(20));
  }
  Err(anyhow!("daemon child did not exit in time"))
}

#[test]
fn cli_restart_starts_then_replaces_daemon() -> Result<()> {
  let dir = TempDir::new("cli")?;
  let sock = dir.path().join("daemon.sock");
  let bin = locate_bbb_bin()?;

  let first_out = run_restart_cli(&bin, &sock)?;
  assert!(
    first_out.contains("daemon started"),
    "unexpected: {first_out}"
  );
  let pid_first = read_daemon_pid(&sock).ok_or(anyhow!("missing pid file after start"))?;

  let second_out = run_restart_cli(&bin, &sock)?;
  assert!(
    second_out.contains("daemon restarted"),
    "unexpected: {second_out}"
  );
  let pid_second = read_daemon_pid(&sock).ok_or(anyhow!("missing pid file after restart"))?;
  assert_ne!(pid_first, pid_second, "restart must replace the daemon");

  let stopped = Runtime::new()?.block_on(stop_daemon(&sock))?;
  assert_eq!(stopped, Some(pid_second));
  assert!(
    Runtime::new()?.block_on(ping_daemon_pid(&sock)).is_none(),
    "socket must be gone"
  );
  assert!(read_daemon_pid(&sock).is_none(), "pid file must be gone");
  OK
}

#[test]
fn stop_daemon_terminates_running_child() -> Result<()> {
  let dir = TempDir::new("child")?;
  let sock = dir.path().join("daemon.sock");
  let mut child = Command::new(locate_bbb_bin()?)
    .arg("--daemon")
    .arg("--sock")
    .arg(&sock)
    .args(["--ports", "1", "--daemon-idle", "60"])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn()?;

  let pid = wait_pid(&sock, Duration::from_secs(10))?;
  assert_eq!(pid, child.id());

  let stopped = Runtime::new()?.block_on(stop_daemon(&sock))?;
  assert_eq!(stopped, Some(pid));
  wait_child_exit(&mut child, Duration::from_secs(5))?;
  assert!(!sock.exists(), "socket file must be removed");
  OK
}

#[test]
fn stop_daemon_ignores_foreign_pid_file() -> Result<()> {
  let dir = TempDir::new("foreign")?;
  let sock = dir.path().join("daemon.sock");
  fs::write(daemon_pid_path(&sock), process::id().to_string())?;

  let stopped = Runtime::new()?.block_on(stop_daemon(&sock))?;
  assert!(stopped.is_none(), "foreign pid must never be signalled");
  assert!(read_daemon_pid(&sock).is_none(), "stale pid file removed");
  OK
}

#[test]
fn stop_daemon_ignores_dead_pid_file() -> Result<()> {
  let dir = TempDir::new("dead")?;
  let sock = dir.path().join("daemon.sock");
  fs::write(daemon_pid_path(&sock), "4194303")?;

  let stopped = Runtime::new()?.block_on(stop_daemon(&sock))?;
  assert!(
    stopped.is_none(),
    "dead pid must not be reported as stopped"
  );
  assert!(read_daemon_pid(&sock).is_none(), "stale pid file removed");
  OK
}

#[test]
fn bootstrap_payload_is_version_prefixed_and_strict() -> Result<()> {
  let ack = BbbSetupAck {
    ok: true,
    err_msg: "ok".to_owned(),
    server_prof_byte_li: vec![1, 2, 3, 4],
    tcp_v4_port: 40_000,
    tcp_v6_port: 40_001,
    recreated: false,
  };
  let raw = encode_vered(&ack)?;
  assert_eq!(Reader::new(&raw).varint()?, PROTO_VER);
  let back: BbbSetupAck = decode_vered(&raw)?;
  assert_eq!(back, ack);

  let mut skewed = raw.clone();
  skewed[0] = 0;
  assert!(matches!(
    decode_vered::<BbbSetupAck>(&skewed),
    Err(Error::ProtoMismatch {
      peer_ver: 0,
      local_ver: PROTO_VER
    })
  ));

  let mut tail = raw;
  tail.push(0xff);
  assert!(matches!(
    decode_vered::<BbbSetupAck>(&tail),
    Err(Error::Codec(MpathCodecError::Trailing))
  ));
  OK
}
