//! Status snapshots and roaming re-bootstrap regression tests.

#![expect(
  clippy::disallowed_methods,
  reason = "test harness waits for daemon startup"
)]

use std::{
  env, fs,
  net::{Ipv4Addr, SocketAddr},
  path::{Path, PathBuf},
  process::{self, Command, Stdio},
  thread,
  time::{Duration, Instant},
};

use aok::{OK, Result, anyhow};
use bbb::{
  ipc::{
    IpcReq, IpcResp, SessionMode, ensure_daemon_connected, ping_daemon_pid, recv_ipc, send_ipc,
    stop_daemon,
  },
  status::{
    ClientKind, ClientPhase, ClientStat, DaemonStat, PathRow, StatBody, collect, human, json,
    load_all, publish, remove, status_dir,
  },
};
use hio::Runtime;
use mpath_link::LinkAddr;

struct TempDir(PathBuf);

impl TempDir {
  fn new(label: &str) -> Result<Self> {
    let dir = env::temp_dir().join(format!("bbb-status-{label}-{}", process::id()));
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

fn udp_row(slot: u8, state: u8, srtt_us: u32) -> PathRow {
  PathRow {
    slot,
    state,
    reliable: false,
    ipv6: false,
    srtt_us,
    loss_ppm: 12_500,
    cwnd: 24_000,
    inflight: 1200,
    tx_byte: 4096,
    rx_byte: 8192,
    mtu: 1400,
    local: None,
    remote: LinkAddr::from_socket_addr(SocketAddr::from((Ipv4Addr::new(203, 0, 113, 9), 41_000))),
  }
}

fn sample_client() -> ClientStat {
  ClientStat {
    pid: process::id(),
    start_unix: 1_700_000_000,
    uuid: [7u8; 16],
    peer: "pj".to_owned(),
    mode: ClientKind::Exec.code(),
    phase: ClientPhase::Connected.code(),
    tcp_only: false,
    age_sec: 42,
    silence_ms: 120,
    srtt_us: 47_000,
    loss_ppm: 2500,
    tx_byte: 4096,
    rx_byte: 8192,
    roam_attempt_cnt: 1,
    roam_retry_sec: 3,
    path_li: vec![udp_row(0, 1, 47_000), udp_row(1, 2, 0)],
  }
}

#[test]
fn snapshot_round_trip_survives_reload() -> Result<()> {
  let dir = TempDir::new("roundtrip")?;
  let sock = dir.path().join("daemon.sock");
  let client = sample_client();
  publish(&sock, StatBody::Client(client.clone()));

  let loaded = load_all(&sock);
  assert_eq!(loaded.len(), 1, "one published snapshot expected");
  match &loaded[0].body {
    StatBody::Client(back) => {
      assert_eq!(back.peer, client.peer);
      assert_eq!(back.phase, client.phase);
      assert_eq!(
        back.path_li, client.path_li,
        "path rows must survive the codec"
      );
    }
    StatBody::Daemon(_) => return Err(anyhow!("expected a client snapshot")),
  }
  remove(&sock, process::id());
  assert!(load_all(&sock).is_empty(), "removed snapshot must be gone");
  OK
}

#[test]
fn dead_process_snapshots_are_pruned() -> Result<()> {
  let dir = TempDir::new("prune")?;
  let sock = dir.path().join("daemon.sock");
  let mut client = sample_client();
  // A pid that cannot be live keeps the test independent of the host process table.
  client.pid = u32::MAX - 1;
  publish(&sock, StatBody::Client(client));
  assert!(
    load_all(&sock).is_empty(),
    "snapshots of dead processes must not be reported"
  );
  assert!(
    status_dir(&sock).read_dir()?.next().is_none(),
    "the stale file itself must be removed"
  );
  OK
}

#[test]
fn render_human_lists_paths_and_json_is_parseable() -> Result<()> {
  let dir = TempDir::new("render")?;
  let sock = dir.path().join("daemon.sock");
  publish(&sock, StatBody::Client(sample_client()));
  publish(
    &sock,
    StatBody::Daemon(DaemonStat {
      // A distinct, always-live pid: one file per pid means kind and pid may not collide.
      pid: 1,
      start_unix: 1_700_000_000,
      sock_path: sock.display().to_string(),
      udp_port_li: vec![41600, 41602],
      tcp_port_li: vec![23277],
      session_cnt: 1,
      active_cnt: 1,
      idle_timeout_sec: 86_400,
    }),
  );

  let report = collect(&sock);
  assert_eq!(report.client_li.len(), 1);
  assert_eq!(report.daemon_li.len(), 1);

  let text = human("test-host", &report, 1_700_000_100);
  assert!(text.contains("daemon"), "daemon section missing: {text}");
  assert!(text.contains("client"), "client section missing: {text}");
  assert!(text.contains("pj"), "peer label missing: {text}");
  assert!(text.contains("live 2"), "live path count missing: {text}");
  assert!(text.contains("udp4"), "lane label missing: {text}");

  let raw = json("test-host", &report, 1_700_000_100);
  assert!(
    raw.starts_with("{\"host\":\"test-host\""),
    "bad json: {raw}"
  );
  assert!(raw.contains("\"peer\":\"pj\""), "peer missing: {raw}");
  assert!(
    raw.contains("\"socket\":") || raw.contains("\"sock\":"),
    "sock missing"
  );
  assert!(raw.ends_with("]}"), "unterminated json: {raw}");
  OK
}

#[test]
fn create_session_is_idempotent_for_a_roaming_client() -> Result<()> {
  let dir = TempDir::new("reuse")?;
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
  let daemon_pid = wait_pid(&sock, Duration::from_secs(15))?;
  assert_eq!(daemon_pid, child.id());

  let uuid = [9u8; 16];
  let mode = SessionMode::Exec {
    cmd_li: vec!["sleep".to_owned(), "30".to_owned()],
  };
  let rt = Runtime::new()?;
  let (first_ok, second_ok) = rt.block_on(async {
    let mut stream = ensure_daemon_connected(&sock, &[]).await?;
    let req = IpcReq::CreateSession {
      uuid,
      mode: mode.clone(),
      idle_timeout_sec: 60,
      peer_visible_ip: None,
      client_prof_byte_li: Vec::new(),
      rebootstrap: false,
    };
    send_ipc(&mut stream, &req).await?;
    let first = match recv_ipc::<IpcResp>(&mut stream).await? {
      IpcResp::SessionCreated { ok, err_msg, .. } => (ok, err_msg),
      other => return Err(anyhow!("unexpected first reply: {other:?}")),
    };
    // The second request models a client that lost every path and re-bootstraps over SSH.
    send_ipc(&mut stream, &req).await?;
    let second = match recv_ipc::<IpcResp>(&mut stream).await? {
      IpcResp::SessionCreated { ok, err_msg, .. } => (ok, err_msg),
      other => return Err(anyhow!("unexpected second reply: {other:?}")),
    };
    Ok::<_, aok::Error>((first, second))
  })?;
  assert!(first_ok.0, "first create failed: {}", first_ok.1);
  assert!(
    second_ok.0,
    "re-bootstrap must reuse the live session, got: {}",
    second_ok.1
  );

  // Status must show exactly one session: reuse must not leak a duplicate PTY.
  let report = collect(&sock);
  assert_eq!(report.daemon_li.len(), 1, "daemon row missing");
  assert_eq!(
    report.daemon_li[0].session_cnt, 1,
    "re-bootstrap registered a duplicate session"
  );

  let stopped = Runtime::new()?.block_on(stop_daemon(&sock))?;
  assert_eq!(stopped, Some(daemon_pid));
  let _ = child.wait();
  OK
}

#[test]
fn utf8_label_truncates_on_char_boundary_and_roundtrips() -> Result<()> {
  let dir = TempDir::new("utf8-label")?;
  let sock = dir.path().join("daemon.sock");
  // 50 three-byte CJK chars = 150 bytes; 128 falls inside a char boundary.
  let long_peer = "中".repeat(50);
  let mut client = sample_client();
  client.peer = long_peer;
  publish(&sock, StatBody::Client(client));

  let loaded = load_all(&sock);
  assert_eq!(
    loaded.len(),
    1,
    "utf8 label > 128 bytes must truncate cleanly and survive reload"
  );
  match &loaded[0].body {
    StatBody::Client(back) => {
      assert!(back.peer.len() <= 128);
      assert_eq!(back.peer, "中".repeat(128 / 3));
    }
    StatBody::Daemon(_) => return Err(anyhow!("expected a client snapshot")),
  }
  OK
}
