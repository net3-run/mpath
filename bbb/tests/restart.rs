//! Restart/bootstrap regression tests: daemon stop+relaunch, pid-file safety, wire versioning.

#![expect(
  clippy::disallowed_methods,
  reason = "test harness waits for daemon startup"
)]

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
use hio::Runtime;
use mpath_codec::{Error as MpathCodecError, Reader};

struct TempDir(PathBuf);

impl TempDir {
  fn new(label: &str) -> Result<Self> {
    // A stale daemon from an interrupted run keeps matching the recorded socket path even after
    // its directory is unlinked, so every run needs a unique directory, not just a unique pid.
    let mut rnd = [0u8; 4];
    getrandom::fill(&mut rnd).map_err(|e| anyhow!("getrandom: {e}"))?;
    let dir = env::temp_dir().join(format!(
      "bbb-restart-{label}-{}-{:08x}",
      process::id(),
      u32::from_le_bytes(rnd)
    ));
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

#[cfg(unix)]
#[test]
fn stop_daemon_never_kills_foreign_child_or_prefix_colliding_socket() -> Result<()> {
  let dir = TempDir::new("toctou")?;
  let sock = dir.path().join("daemon.sock");
  let other_sock = dir.path().join("daemon.sock2");
  let bin = locate_bbb_bin()?;

  // 1. Live non-daemon process whose PID is forged into `daemon.sock.pid` must remain untouched.
  let mut bystander = Command::new("sleep")
    .arg("30")
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn()?;
  fs::write(daemon_pid_path(&sock), bystander.id().to_string())?;
  let stopped = Runtime::new()?.block_on(stop_daemon(&sock))?;
  assert!(
    stopped.is_none(),
    "foreign bystander pid must not be signalled"
  );
  assert!(
    bystander.try_wait()?.is_none(),
    "bystander child must remain alive"
  );
  let _ = bystander.kill();
  let _ = bystander.wait();

  // 2. A live daemon bound to `daemon.sock2` must NOT match `stop_daemon(daemon.sock)` by prefix.
  let mut other_daemon = Command::new(&bin)
    .arg("--daemon")
    .arg("--sock")
    .arg(&other_sock)
    .args(["--ports", "1", "--daemon-idle", "60"])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null())
    .spawn()?;
  let other_pid = wait_pid(&other_sock, Duration::from_secs(10))?;
  assert_eq!(other_pid, other_daemon.id());

  let stopped_prefix = Runtime::new()?.block_on(stop_daemon(&sock))?;
  assert!(
    stopped_prefix.is_none(),
    "prefix-colliding daemon.sock2 must not be matched by daemon.sock"
  );
  assert!(
    other_daemon.try_wait()?.is_none(),
    "daemon.sock2 process must stay alive"
  );
  assert_eq!(
    Runtime::new()?.block_on(ping_daemon_pid(&other_sock)),
    Some(other_pid)
  );

  let stopped_other = Runtime::new()?.block_on(stop_daemon(&other_sock))?;
  assert_eq!(stopped_other, Some(other_pid));
  wait_child_exit(&mut other_daemon, Duration::from_secs(5))?;
  OK
}
