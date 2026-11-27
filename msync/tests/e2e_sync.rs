use std::{
  cell::Cell,
  env::{temp_dir, var_os},
  fs,
  io::{BufRead, BufReader, Error as IoError, ErrorKind, Read, Write},
  net::{
    Shutdown, SocketAddr, TcpListener as StdTcpListener, TcpStream as StdTcpStream, UdpSocket,
  },
  path::{Path, PathBuf},
  process::{Child, ChildStderr, Command as ProcessCommand, Output, Stdio, id as process_id},
  result::Result as StdResult,
  str,
  sync::mpsc::{Receiver, channel},
  thread::{self, JoinHandle},
  time::{Duration, SystemTime, UNIX_EPOCH},
};

use aes_gcm::{
  Aes256Gcm,
  aead::{AeadInPlace, KeyInit},
};
use aok::{OK, Void, anyhow};
use mpath_cc::CongestionMode;
use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_ctl::{ControlChannel, ControlMsg, Error as CtlError, PeerEndpoint};
use mpath_ssh::{
  CipherKind, HostKeyPolicy, RequestTty, SshAuthConfig, SshTarget, StdioControlChannel,
};
use msync::{
  ConflictPolicy, Result as MsyncResult, SyncConfig, SyncMode, SyncSetupReq, SyncStats,
  bootstrap_client_over_ctl, bootstrap_server_over_ctl,
  cli::{CommonOpt, CompressMode, PullOpt, PushOpt, ServeOpt, SyncOpt},
  payload_root,
  runner::{
    run_bidi_cmd, run_pull_cmd, run_push_cmd, run_serve_notify,
    ssh::{SshSyncJob, run_ssh_sync_with_target},
  },
};
use qio::{
  Runtime,
  buf::{AsyncReadRent, WriteRentExt},
  chan::{AsyncRx, MAsyncTx, mpsc},
  net::current_net_core,
  spawn_local,
  tcp::{TcpListener, TcpStream},
};
use sha2::{Digest, Sha256};
use signature::Signer;
use ssh_encoding::Encode as _;
use ssh_key::{LineEnding, PrivateKey, private::Ed25519Keypair};
use x25519_dalek::{PublicKey as X25519Public, StaticSecret};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

thread_local! {
  static TMP_SEQ: Cell<u64> = const { Cell::new(0) };
  static E2E_PORT_CURSOR: Cell<u16> = const { Cell::new(0) };
}

struct TempDir(PathBuf);

impl TempDir {
  fn new(label: &str) -> aok::Result<Self> {
    let seq = TMP_SEQ.with(|c| {
      let cur = c.get();
      let next = if cur == 0 {
        let mut buf = [0u8; 4];
        let _ = getrandom::fill(&mut buf);
        (u64::from(u32::from_le_bytes(buf)) << 16) | 1
      } else {
        cur.wrapping_add(1)
      };
      c.set(next);
      next
    });
    let nanos = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .unwrap_or_default()
      .as_nanos();
    let pid = process_id();
    let path = temp_dir().join(format!("msync-e2e-{label}-{pid}-{nanos}-{seq}"));
    fs::create_dir_all(&path)?;
    Ok(Self(path))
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

struct ChildGuard {
  child: Option<Child>,
  stderr_handle: Option<JoinHandle<String>>,
}

impl ChildGuard {
  fn wait_output(mut self) -> aok::Result<(Output, String)> {
    let child = self.child.take().ok_or_else(|| anyhow!("child missing"))?;
    let out = child.wait_with_output()?;
    let stderr_text = self
      .stderr_handle
      .take()
      .and_then(|h| h.join().ok())
      .unwrap_or_default();
    Ok((out, stderr_text))
  }
}

impl Drop for ChildGuard {
  fn drop(&mut self) {
    if let Some(mut child) = self.child.take() {
      let _ = child.kill();
      let _ = child.wait();
    }
    if let Some(handle) = self.stderr_handle.take() {
      let _ = handle.join();
    }
  }
}

struct RunningServer {
  guard: ChildGuard,
  port: u16,
}

fn pick_udp_port_base(port_cnt: usize) -> aok::Result<u16> {
  let step = u16::try_from(port_cnt.max(1)).unwrap_or(4);
  let mut rand_buf = [0u8; 2];
  let _ = getrandom::fill(&mut rand_buf);
  let jitter = (u16::from_le_bytes(rand_buf) % 450) * 16;
  let seed = 20_000 + (u16::try_from(process_id() % 400).unwrap_or(0) * 16 + jitter) % 7_500;
  for _ in 0..128 {
    let base = E2E_PORT_CURSOR.with(|c| {
      let cur = c.get();
      let start = if (20_000..=27_800).contains(&cur) {
        cur
      } else {
        seed
      };
      c.set(start + step);
      start
    });
    let mut held = Vec::with_capacity(port_cnt);
    let mut all_ok = true;
    for offset in 0..port_cnt {
      let port = base + u16::try_from(offset).unwrap_or(0);
      match UdpSocket::bind(("127.0.0.1", port)) {
        Ok(sock) => held.push(sock),
        Err(_) => {
          all_ok = false;
          break;
        }
      }
    }
    if all_ok {
      return Ok(base);
    }
  }
  Err(anyhow!(
    "failed to reserve {port_cnt} consecutive UDP ports"
  ))
}

fn default_common() -> CommonOpt {
  CommonOpt {
    port_cnt: 4,
    tcp_conn_cnt: 3,
    worker_cnt: 1,
    pin_cpu: false,
    cc_mode: CongestionMode::Highspeed,
    compress: CompressMode::Auto,
    subdir: None,
    respect_gitignore: true,
    ignore_file: None,
    exclude_li: Vec::new(),
    delete: false,
    dry_run: false,
    verbose: false,
    quiet: false,
    progress: false,
    stall_timeout_secs: 60,
    conflict: ConflictPolicy::Newest,
    watch: false,
    secret: Some("e2e-test-secret".to_owned()),
    secret_ro: false,
    secret_file: None,
    insecure_dev_secret: false,
    json: false,
  }
}

fn wait_for_ready_line(
  stderr: ChildStderr,
) -> (Receiver<StdResult<String, String>>, JoinHandle<String>) {
  let (tx, rx) = channel();
  let handle = thread::spawn(move || {
    let mut reader = BufReader::new(stderr);
    let mut all = String::new();
    let mut line = String::new();
    let mut sent = false;
    loop {
      line.clear();
      match reader.read_line(&mut line) {
        Ok(0) => break,
        Ok(_) => {
          all.push_str(&line);
          if !sent && line.contains("msync serve listening on") {
            sent = true;
            let _ = tx.send(Ok(line.clone()));
          }
        }
        Err(err) => {
          if !sent {
            sent = true;
            let _ = tx.send(Err(err.to_string()));
          }
          break;
        }
      }
    }
    if !sent {
      let _ = tx.send(Err(format!(
        "server exited before ready line; stderr={all}"
      )));
    }
    all
  });
  (rx, handle)
}

fn spawn_serve_once(
  bin: &str,
  dir: &Path,
  extra_arg_li: &[&str],
  port_cnt: usize,
) -> aok::Result<RunningServer> {
  let dir_str = dir.to_str().ok_or_else(|| anyhow!("non-utf8 dir"))?;
  let port_cnt_str = port_cnt.to_string();
  let mut last_err = anyhow!("failed to spawn serve");
  for _ in 0..8 {
    let port = pick_udp_port_base(port_cnt)?;
    let listen = format!("127.0.0.1:{port}");
    let mut child = ProcessCommand::new(bin)
      .args([
        "serve",
        dir_str,
        "--listen",
        &listen,
        "--once",
        "--ports",
        &port_cnt_str,
        "--no-pin",
      ])
      .args(extra_arg_li)
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()?;
    let stderr = child
      .stderr
      .take()
      .ok_or_else(|| anyhow!("missing child stderr"))?;
    let (rx, stderr_handle) = wait_for_ready_line(stderr);
    let guard = ChildGuard {
      child: Some(child),
      stderr_handle: Some(stderr_handle),
    };
    match rx.recv_timeout(Duration::from_secs(10)) {
      Ok(Ok(_)) => return Ok(RunningServer { guard, port }),
      Ok(Err(msg)) => last_err = anyhow!("{msg}"),
      Err(err) => last_err = anyhow!("ready wait failed: {err}"),
    }
  }
  Err(last_err)
}

fn spawn_serve_thread(
  opt: ServeOpt,
) -> (
  JoinHandle<MsyncResult<Option<SyncStats>>>,
  Receiver<SocketAddr>,
) {
  let (ready_tx, ready_rx) = channel();
  let handle = thread::spawn(move || run_serve_notify(opt, Some(ready_tx)));
  (handle, ready_rx)
}

fn assert_json_metrics(line: &str) {
  let trimmed = line.trim();
  assert!(
    trimmed.starts_with('{') && trimmed.ends_with('}'),
    "bad json: {trimmed}"
  );
  for key in [
    "\"elapsed_ms\":",
    "\"total_files\":",
    "\"logical_bytes\":",
    "\"wire_bytes\":",
    "\"compressed_bytes\":",
    "\"reused_bytes\":",
    "\"throughput_mbps\":",
    "\"cc_mode\":",
    "\"ports_used\":",
    "\"loss_retransmits\":",
    "\"loss_ppm\":",
    "\"root_digest\":\"",
  ] {
    assert!(trimmed.contains(key), "missing {key} in {trimmed}");
  }
}

#[test]
fn single_file_push_transfers_only_target_file() -> Void {
  let src_dir = TempDir::new("single-src")?;
  let dst_dir = TempDir::new("single-dst")?;

  let target_data = vec![0x5a; 192 * 1024];
  let expected_digest = payload_root(&target_data);
  let target_file = src_dir.path().join("foo.bin");
  fs::write(&target_file, &target_data)?;
  fs::write(src_dir.path().join("sibling_a.txt"), b"must-not-sync-a")?;
  fs::create_dir_all(src_dir.path().join("nested"))?;
  fs::write(
    src_dir.path().join("nested/sibling_b.txt"),
    b"must-not-sync-b",
  )?;

  let port = pick_udp_port_base(4)?;
  let (srv_handle, ready_rx) = spawn_serve_thread(ServeOpt {
    dir: dst_dir.path().to_path_buf(),
    listen: format!("127.0.0.1:{port}").parse().expect("valid"),
    max_session_cnt: Some(1),
    common: default_common(),
  });
  let bound = ready_rx
    .recv_timeout(Duration::from_secs(10))
    .map_err(|err| anyhow!("serve ready timeout: {err}"))?;

  let stat = run_push_cmd(PushOpt {
    src: target_file,
    peer: bound.to_string(),
    common: default_common(),
  })?;
  let srv_stat = srv_handle
    .join()
    .map_err(|_| anyhow!("serve thread panicked"))??
    .ok_or_else(|| anyhow!("expected Serve stats"))?;

  let landed = fs::read(dst_dir.path().join("foo.bin"))?;
  assert_eq!(payload_root(&landed), expected_digest);
  assert!(!dst_dir.path().join("sibling_a.txt").exists());
  assert!(!dst_dir.path().join("nested/sibling_b.txt").exists());
  assert_eq!(stat.total_files, 1);
  assert_eq!(srv_stat.total_files, 1);
  assert!(
    stat.ports_used >= 4,
    "expected 4 ports, got {}",
    stat.ports_used
  );
  OK
}

fn make_varied_payload(total: usize, seed: u64) -> Vec<u8> {
  let mut buf = Vec::with_capacity(total);
  let mut x = seed;
  while buf.len() < total {
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    let byte_li = x.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes();
    let take = byte_li.len().min(total - buf.len());
    buf.extend_from_slice(&byte_li[..take]);
  }
  buf
}

#[test]
fn binary_serve_once_push_pull_sync_and_json_output() -> Void {
  let bin = env!("CARGO_BIN_EXE_msync");
  if var_os("CARGO").is_none() && !Path::new(bin).is_file() {
    return OK;
  }
  let srv_dir = TempDir::new("bin-srv")?;
  let push_dir = TempDir::new("bin-push")?;
  let pull_dir = TempDir::new("bin-pull")?;
  let sync_dir = TempDir::new("bin-sync")?;

  let large = make_varied_payload(512 * 1024, 0x1234_5678_9abc_def0);
  fs::write(push_dir.path().join("bundle.tar"), &large)?;
  fs::create_dir_all(push_dir.path().join("src"))?;
  fs::write(push_dir.path().join("src/main.rs"), b"fn main() {}\n")?;

  let srv1 = spawn_serve_once(bin, srv_dir.path(), &["--secret", "bin-secret"], 4)?;
  let push_out = ProcessCommand::new(bin)
    .args([
      "push",
      push_dir.path().to_str().expect("utf8"),
      &format!("127.0.0.1:{}", srv1.port),
      "--ports",
      "4",
      "--no-pin",
      "--secret",
      "bin-secret",
      "--json",
    ])
    .output()?;
  assert!(
    push_out.status.success(),
    "push failed: {}",
    String::from_utf8_lossy(&push_out.stderr)
  );
  let push_stdout = String::from_utf8(push_out.stdout)?;
  assert_json_metrics(&push_stdout);

  let (srv1_res, srv1_err) = srv1.guard.wait_output()?;
  assert!(srv1_res.status.success(), "srv1 failed: {srv1_err}");
  assert_eq!(fs::read(srv_dir.path().join("bundle.tar"))?, large);
  assert_eq!(
    fs::read(srv_dir.path().join("src/main.rs"))?,
    b"fn main() {}\n"
  );

  let mut modified = large.clone();
  let tail = modified.len() - 4096;
  modified[tail..].fill(b'Z');
  fs::write(push_dir.path().join("bundle.tar"), &modified)?;

  let srv2 = spawn_serve_once(
    bin,
    srv_dir.path(),
    &["--secret", "bin-secret", "--json"],
    4,
  )?;
  let delta_out = ProcessCommand::new(bin)
    .args([
      "push",
      push_dir.path().to_str().expect("utf8"),
      &format!("127.0.0.1:{}", srv2.port),
      "--ports",
      "4",
      "--no-pin",
      "--secret",
      "bin-secret",
      "--json",
    ])
    .output()?;
  assert!(
    delta_out.status.success(),
    "delta push failed: {}",
    String::from_utf8_lossy(&delta_out.stderr)
  );
  let delta_json = String::from_utf8(delta_out.stdout)?;
  assert_json_metrics(&delta_json);

  let (srv2_res, srv2_err) = srv2.guard.wait_output()?;
  assert!(srv2_res.status.success(), "srv2 failed: {srv2_err}");
  let srv2_json = String::from_utf8(srv2_res.stdout)?;
  assert_json_metrics(&srv2_json);
  assert!(
    !srv2_json.contains("\"reused_bytes\":0,"),
    "expected reused_bytes > 0 on receiver in delta push, got {srv2_json}"
  );

  let srv3 = spawn_serve_once(bin, srv_dir.path(), &["--secret", "bin-secret"], 4)?;
  let pull_out = ProcessCommand::new(bin)
    .args([
      "pull",
      &format!("127.0.0.1:{}", srv3.port),
      pull_dir.path().to_str().expect("utf8"),
      "--ports",
      "4",
      "--no-pin",
      "--secret",
      "bin-secret",
      "--json",
    ])
    .output()?;
  assert!(
    pull_out.status.success(),
    "pull failed: {}",
    String::from_utf8_lossy(&pull_out.stderr)
  );
  assert_json_metrics(&String::from_utf8(pull_out.stdout)?);
  let (srv3_res, srv3_err) = srv3.guard.wait_output()?;
  assert!(srv3_res.status.success(), "srv3 failed: {srv3_err}");
  assert_eq!(fs::read(pull_dir.path().join("bundle.tar"))?, modified);

  fs::write(sync_dir.path().join("from_client.txt"), b"bidi-client")?;
  let port4 = pick_udp_port_base(4)?;
  let mut srv4_common = default_common();
  srv4_common.secret = Some("bin-secret".to_owned());
  let (srv4, ready4_rx) = spawn_serve_thread(ServeOpt {
    dir: srv_dir.path().to_path_buf(),
    listen: format!("127.0.0.1:{port4}").parse().expect("valid"),
    max_session_cnt: Some(1),
    common: srv4_common,
  });
  let bound4 = ready4_rx
    .recv_timeout(Duration::from_secs(10))
    .map_err(|err| anyhow!("serve4 ready timeout: {err}"))?;

  let mut cli4_common = default_common();
  cli4_common.secret = Some("bin-secret".to_owned());
  let _ = run_bidi_cmd(SyncOpt {
    local_dir: sync_dir.path().to_path_buf(),
    peer: bound4.to_string(),
    common: cli4_common,
  })?;
  let _ = srv4
    .join()
    .map_err(|_| anyhow!("serve thread panicked"))??;
  assert_eq!(
    fs::read(srv_dir.path().join("from_client.txt"))?,
    b"bidi-client"
  );
  assert_eq!(
    fs::read(sync_dir.path().join("src/main.rs"))?,
    b"fn main() {}\n"
  );
  OK
}

#[test]
fn ignore_and_no_gitignore_end_to_end() -> Void {
  let srv_dir = TempDir::new("ign-srv")?;
  let dst_gi = TempDir::new("ign-dst-gi")?;
  let dst_nogi = TempDir::new("ign-dst-nogi")?;

  fs::write(srv_dir.path().join(".gitignore"), "*.log\n")?;
  fs::write(srv_dir.path().join(".msync.ignore"), "*.tmp\n")?;
  fs::write(srv_dir.path().join("keep.txt"), b"keep")?;
  fs::write(srv_dir.path().join("skip.log"), b"gitignore-skip")?;
  fs::write(srv_dir.path().join("skip.tmp"), b"msync-skip")?;

  let port1 = pick_udp_port_base(4)?;
  let (srv1, ready1_rx) = spawn_serve_thread(ServeOpt {
    dir: srv_dir.path().to_path_buf(),
    listen: format!("127.0.0.1:{port1}").parse().expect("valid"),
    max_session_cnt: Some(1),
    common: default_common(),
  });
  let bound1 = ready1_rx
    .recv_timeout(Duration::from_secs(10))
    .map_err(|err| anyhow!("serve1 ready timeout: {err}"))?;
  let _ = run_pull_cmd(PullOpt {
    peer: bound1.to_string(),
    dst: dst_gi.path().to_path_buf(),
    common: default_common(),
  })?;
  let _ = srv1
    .join()
    .map_err(|_| anyhow!("serve thread panicked"))??;

  assert!(dst_gi.path().join("keep.txt").exists());
  assert!(!dst_gi.path().join("skip.log").exists());
  assert!(!dst_gi.path().join("skip.tmp").exists());

  let port2 = pick_udp_port_base(4)?;
  let mut srv2_common = default_common();
  srv2_common.respect_gitignore = false;
  let (srv2, ready2_rx) = spawn_serve_thread(ServeOpt {
    dir: srv_dir.path().to_path_buf(),
    listen: format!("127.0.0.1:{port2}").parse().expect("valid"),
    max_session_cnt: Some(1),
    common: srv2_common,
  });
  let bound2 = ready2_rx
    .recv_timeout(Duration::from_secs(10))
    .map_err(|err| anyhow!("serve2 ready timeout: {err}"))?;
  let mut cli2_common = default_common();
  cli2_common.respect_gitignore = false;
  let _ = run_pull_cmd(PullOpt {
    peer: bound2.to_string(),
    dst: dst_nogi.path().to_path_buf(),
    common: cli2_common,
  })?;
  let _ = srv2
    .join()
    .map_err(|_| anyhow!("serve thread panicked"))??;

  assert!(dst_nogi.path().join("keep.txt").exists());
  assert!(dst_nogi.path().join("skip.log").exists());
  assert!(!dst_nogi.path().join("skip.tmp").exists());
  OK
}

#[test]
fn serve_max_sessions_handles_sequential_clients() -> Void {
  let src1 = TempDir::new("multi-src1")?;
  let src2 = TempDir::new("multi-src2")?;
  let srv_dir = TempDir::new("multi-srv")?;
  fs::write(src1.path().join("one.txt"), b"first-session")?;
  fs::write(src2.path().join("two.txt"), b"second-session")?;

  let port = pick_udp_port_base(4)?;
  let (srv, ready_rx) = spawn_serve_thread(ServeOpt {
    dir: srv_dir.path().to_path_buf(),
    listen: format!("127.0.0.1:{port}").parse().expect("valid"),
    max_session_cnt: Some(2),
    common: default_common(),
  });

  let bound1 = ready_rx
    .recv_timeout(Duration::from_secs(10))
    .map_err(|err| anyhow!("serve ready #1 timeout: {err}"))?;
  let _ = run_push_cmd(PushOpt {
    src: src1.path().to_path_buf(),
    peer: bound1.to_string(),
    common: default_common(),
  })?;

  let bound2 = ready_rx
    .recv_timeout(Duration::from_secs(10))
    .map_err(|err| anyhow!("serve ready #2 timeout: {err}"))?;
  let _ = run_push_cmd(PushOpt {
    src: src2.path().to_path_buf(),
    peer: bound2.to_string(),
    common: default_common(),
  })?;

  let _ = srv.join().map_err(|_| anyhow!("serve thread panicked"))??;
  assert_eq!(fs::read(srv_dir.path().join("one.txt"))?, b"first-session");
  assert_eq!(fs::read(srv_dir.path().join("two.txt"))?, b"second-session");
  OK
}

#[test]
fn dry_run_and_exclude_end_to_end() -> Void {
  let src_dir = TempDir::new("dry-src")?;
  let dst_dir = TempDir::new("dry-dst")?;
  fs::write(src_dir.path().join("app.bin"), b"compiled-app")?;
  fs::write(src_dir.path().join("trace.log"), b"ignore-this")?;

  let port = pick_udp_port_base(4)?;
  let (srv, ready_rx) = spawn_serve_thread(ServeOpt {
    dir: dst_dir.path().to_path_buf(),
    listen: format!("127.0.0.1:{port}").parse().expect("valid"),
    max_session_cnt: Some(2),
    common: default_common(),
  });

  // 1. Dry-run push leaves dst_dir untouched while reporting planned files.
  let bound1 = ready_rx
    .recv_timeout(Duration::from_secs(10))
    .map_err(|err| anyhow!("serve dry timeout: {err}"))?;
  let mut dry_common = default_common();
  dry_common.dry_run = true;
  dry_common.exclude_li = vec!["*.log".to_owned()];
  let dry_stat = run_push_cmd(PushOpt {
    src: src_dir.path().to_path_buf(),
    peer: bound1.to_string(),
    common: dry_common,
  })?;
  assert!(dry_stat.dry_run);
  assert_eq!(dry_stat.planned_push_li, vec!["app.bin"]);
  assert!(!dst_dir.path().join("app.bin").exists());
  assert!(!dst_dir.path().join(".msync").exists());

  // 2. Real push with --exclude syncs app.bin while omitting trace.log.
  let bound2 = ready_rx
    .recv_timeout(Duration::from_secs(10))
    .map_err(|err| anyhow!("serve real timeout: {err}"))?;
  let mut real_common = default_common();
  real_common.exclude_li = vec!["*.log".to_owned()];
  let _ = run_push_cmd(PushOpt {
    src: src_dir.path().to_path_buf(),
    peer: bound2.to_string(),
    common: real_common,
  })?;
  let _ = srv.join().map_err(|_| anyhow!("serve thread panicked"))??;

  assert_eq!(fs::read(dst_dir.path().join("app.bin"))?, b"compiled-app");
  assert!(!dst_dir.path().join("trace.log").exists());
  OK
}

fn open_client_pipe_ctl(reader: StdTcpStream, writer: StdTcpStream) -> aok::Result<BridgedCtl> {
  let (in_tx, in_rx) = mpsc::bounded_block_async::<StdResult<ControlMsg, CtlError>>(64);
  thread::spawn(move || {
    let mut rd = reader;
    let mut pre = [0u8; 7];
    if let Err(err) = rd.read_exact(&mut pre) {
      let _ = in_tx.send(Err(CtlError::Io(err)));
      return;
    }
    if pre != mpath_ssh::CTL_PRELUDE {
      let _ = in_tx.send(Err(CtlError::Io(IoError::new(
        ErrorKind::InvalidData,
        "invalid client pipe prelude",
      ))));
      return;
    }
    loop {
      let mut len_buf = [0u8; 4];
      if let Err(err) = rd.read_exact(&mut len_buf) {
        let mapped = if err.kind() == ErrorKind::UnexpectedEof {
          CtlError::Closed
        } else {
          CtlError::Io(err)
        };
        let _ = in_tx.send(Err(mapped));
        break;
      }
      let len = usize::try_from(u32::from_be_bytes(len_buf)).unwrap_or(0);
      let mut body = vec![0u8; len];
      if let Err(err) = rd.read_exact(&mut body) {
        let _ = in_tx.send(Err(CtlError::Io(err)));
        break;
      }
      let mut r = Reader::new(&body);
      match ControlMsg::decode(&mut r) {
        Ok(msg) => {
          if in_tx.send(Ok(msg)).is_err() {
            break;
          }
        }
        Err(err) => {
          let _ = in_tx.send(Err(CtlError::Codec(err)));
          break;
        }
      }
    }
  });

  let (out_tx, out_rx) = mpsc::bounded_async_block::<Option<ControlMsg>>(64);
  thread::spawn(move || {
    let mut wr = writer;
    let mut scratch = vec![0u8; 4096];
    while let Ok(Some(msg)) = out_rx.recv() {
      let mut w = Writer::new(&mut scratch);
      if msg.encode(&mut w).is_err() {
        break;
      }
      let len = w.position();
      let len_be = u32::try_from(len).unwrap_or(0).to_be_bytes();
      if wr.write_all(&len_be).is_err()
        || wr.write_all(&scratch[..len]).is_err()
        || wr.flush().is_err()
      {
        break;
      }
    }
    let _ = wr.shutdown(Shutdown::Write);
  });

  Ok(BridgedCtl {
    remote: PeerEndpoint::ssh(b"srv"),
    rx: in_rx,
    tx: out_tx,
  })
}

#[test]
fn bootstrap_udp_punch_and_tcp_fallback_via_stdio_ctl() -> Void {
  for tcp_only in [false, true] {
    let src_dir = TempDir::new("ctl-src")?;
    let dst_dir = TempDir::new("ctl-dst")?;
    let payload = make_varied_payload(96 * 1024, if tcp_only { 77 } else { 88 });
    fs::write(src_dir.path().join("data.bin"), &payload)?;

    let listener = StdTcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let cli_sock = StdTcpStream::connect(addr)?;
    let (srv_sock, _) = listener.accept()?;

    let cli_ctl = open_client_pipe_ctl(cli_sock.try_clone()?, cli_sock)?;

    let srv_root = dst_dir.path().to_path_buf();
    let srv_handle = thread::spawn(move || -> MsyncResult<SyncStats> {
      let srv_ctl = StdioControlChannel::from_pipes(
        PeerEndpoint::ssh(b"cli"),
        srv_sock.try_clone()?,
        srv_sock,
      )?;
      let rt = Runtime::new()?;
      let mut cfg = SyncConfig::new(srv_root);
      cfg.pin_cpu = false;
      cfg.port_cnt = 4;
      cfg.tcp_conn_cnt = 3;
      rt.block_on(bootstrap_server_over_ctl(&srv_ctl, cfg))
    });

    let cli_root = src_dir.path().to_path_buf();
    let cli_stat = Runtime::new()?.block_on(async move {
      let mut cfg = SyncConfig::new(cli_root);
      cfg.pin_cpu = false;
      cfg.port_cnt = 4;
      cfg.tcp_conn_cnt = 3;
      cfg.mode = SyncMode::Push;
      let req = SyncSetupReq {
        mode: SyncMode::Push,
        remote_path: String::new(),
        port_cnt: 4,
        tcp_conn_cnt: 3,
        cc_mode: CongestionMode::Highspeed,
        delete: false,
        dry_run: false,
        conflict_policy: ConflictPolicy::Newest,
        tcp_only,
        compress_disabled: false,
        compression_level_u8: None,
        respect_gitignore: true,
        exclude_li: Vec::new(),
        subdir: None,
        secret: [0x55; 32],
        peer_visible_ip: Some("127.0.0.1".parse().expect("v4")),
      };
      bootstrap_client_over_ctl(&cli_ctl, Some("127.0.0.1".parse().expect("v4")), cfg, req).await
    })?;

    let _srv_stat = srv_handle
      .join()
      .map_err(|_| anyhow!("bootstrap server panicked"))??;
    assert_eq!(cli_stat.total_files, 1);
    if tcp_only {
      assert!(
        (1..=3).contains(&cli_stat.ports_used),
        "expected 1..=3 concurrent TCP fallback paths, got {}",
        cli_stat.ports_used
      );
    }
    assert_eq!(fs::read(dst_dir.path().join("data.bin"))?, payload);
  }
  OK
}

#[test]
fn bootstrap_tcp_punch_fallback_when_direct_tcp_is_unreachable() -> Void {
  // The server listens on 127.0.0.1, while the client dials 127.0.0.2, so the
  // direct TCP attempt is refused and the synchronized simultaneous open runs.
  let src_dir = TempDir::new("ctl-punch-src")?;
  let dst_dir = TempDir::new("ctl-punch-dst")?;
  let payload = make_varied_payload(64 * 1024, 91);
  fs::write(src_dir.path().join("data.bin"), &payload)?;

  let listener = StdTcpListener::bind("127.0.0.1:0")?;
  let addr = listener.local_addr()?;
  let cli_sock = StdTcpStream::connect(addr)?;
  let (srv_sock, _) = listener.accept()?;
  let cli_ctl = open_client_pipe_ctl(cli_sock.try_clone()?, cli_sock)?;

  let srv_root = dst_dir.path().to_path_buf();
  let srv_handle = thread::spawn(move || -> MsyncResult<SyncStats> {
    let srv_ctl =
      StdioControlChannel::from_pipes(PeerEndpoint::ssh(b"cli"), srv_sock.try_clone()?, srv_sock)?;
    let rt = Runtime::new()?;
    let mut cfg = SyncConfig::new(srv_root);
    cfg.pin_cpu = false;
    cfg.port_cnt = 1;
    cfg.tcp_conn_cnt = 1;
    rt.block_on(bootstrap_server_over_ctl(&srv_ctl, cfg))
  });

  let cli_root = src_dir.path().to_path_buf();
  let cli_stat = Runtime::new()?.block_on(async move {
    let mut cfg = SyncConfig::new(cli_root);
    cfg.pin_cpu = false;
    cfg.port_cnt = 1;
    cfg.tcp_conn_cnt = 1;
    cfg.mode = SyncMode::Push;
    let req = SyncSetupReq {
      mode: SyncMode::Push,
      remote_path: String::new(),
      port_cnt: 1,
      tcp_conn_cnt: 1,
      cc_mode: CongestionMode::Highspeed,
      delete: false,
      dry_run: false,
      conflict_policy: ConflictPolicy::Newest,
      tcp_only: true,
      compress_disabled: false,
      compression_level_u8: None,
      respect_gitignore: true,
      exclude_li: Vec::new(),
      subdir: None,
      secret: [0x56; 32],
      peer_visible_ip: Some("127.0.0.1".parse().expect("v4")),
    };
    bootstrap_client_over_ctl(&cli_ctl, Some("127.0.0.2".parse().expect("v4")), cfg, req).await
  })?;

  let _srv_stat = srv_handle
    .join()
    .map_err(|_| anyhow!("bootstrap server panicked"))??;
  assert_eq!(cli_stat.total_files, 1);
  assert_eq!(cli_stat.ports_used, 1);
  assert_eq!(fs::read(dst_dir.path().join("data.bin"))?, payload);
  OK
}

struct MockSshBuf(Vec<u8>);

impl MockSshBuf {
  fn with_msg(t: u8) -> Self {
    Self(vec![t])
  }
  fn bool(&mut self, v: bool) {
    self.0.push(u8::from(v));
  }
  fn u32(&mut self, v: u32) {
    self.0.extend_from_slice(&v.to_be_bytes());
  }
  fn bytes(&mut self, v: &[u8]) {
    self.u32(v.len() as u32);
    self.0.extend_from_slice(v);
  }
  fn str(&mut self, v: &str) {
    self.bytes(v.as_bytes());
  }
  fn mpint(&mut self, raw: &[u8]) {
    let mut s = raw;
    while s.len() > 1 && s[0] == 0 {
      s = &s[1..];
    }
    if s[0] & 0x80 != 0 {
      self.u32((s.len() + 1) as u32);
      self.0.push(0);
      self.0.extend_from_slice(s);
    } else {
      self.bytes(s);
    }
  }
}

struct MockReader<'a>(&'a [u8]);

impl<'a> MockReader<'a> {
  fn take(&mut self, n: usize) -> &'a [u8] {
    let (a, b) = self.0.split_at(n);
    self.0 = b;
    a
  }
  fn u32(&mut self) -> u32 {
    let b = self.take(4);
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
  }
  fn bool(&mut self) -> bool {
    self.take(1)[0] != 0
  }
  fn bytes(&mut self) -> &'a [u8] {
    let n = self.u32() as usize;
    self.take(n)
  }
  fn str(&mut self) -> &'a str {
    str::from_utf8(self.bytes()).expect("utf8")
  }
}

struct MockGcmCipher {
  enabled: bool,
  key: Vec<u8>,
  iv: [u8; 12],
}

impl MockGcmCipher {
  fn none() -> Self {
    Self {
      enabled: false,
      key: Vec::new(),
      iv: [0; 12],
    }
  }

  fn bump_iv(&mut self) {
    let c = u64::from_be_bytes(self.iv[4..12].try_into().expect("iv"));
    self.iv[4..12].copy_from_slice(&c.wrapping_add(1).to_be_bytes());
  }

  fn seal(&mut self, payload: &[u8]) -> Vec<u8> {
    let kind = if self.enabled {
      CipherKind::Aes256Gcm
    } else {
      CipherKind::None
    };
    let align = kind.block_size();
    let unpadded = if kind.tag_len() == 0 {
      4 + 1 + payload.len()
    } else {
      1 + payload.len()
    };
    let mut pad_len = align - (unpadded % align);
    if pad_len < 4 {
      pad_len += align;
    }
    let body_len = 1 + payload.len() + pad_len;
    let mut pkt = Vec::with_capacity(4 + body_len + kind.tag_len());
    pkt.extend_from_slice(&(body_len as u32).to_be_bytes());
    pkt.push(pad_len as u8);
    pkt.extend_from_slice(payload);
    pkt.resize(4 + body_len, 0x55);
    if self.enabled {
      let nonce = self.iv;
      self.bump_iv();
      let cipher = Aes256Gcm::new_from_slice(&self.key[..32]).expect("aes");
      let (aad, body) = pkt.split_at_mut(4);
      let tag = cipher
        .encrypt_in_place_detached((&nonce).into(), aad, body)
        .expect("gcm");
      pkt.extend_from_slice(tag.as_slice());
    }
    pkt
  }

  async fn read_pkt<R: AsyncReadRent>(
    &mut self,
    rd: &mut R,
    stash: &mut Vec<u8>,
  ) -> Option<Vec<u8>> {
    let tag_len = if self.enabled { 16 } else { 0 };
    while stash.len() < 4 {
      let (r, b) = rd.read(Vec::with_capacity(4096)).await;
      let n = r.ok()?;
      if n == 0 {
        return None;
      }
      stash.extend_from_slice(&b[..n]);
    }
    let body_len = u32::from_be_bytes(stash[..4].try_into().expect("len")) as usize;
    let total = 4 + body_len + tag_len;
    while stash.len() < total {
      let (r, b) = rd.read(Vec::with_capacity(4096)).await;
      let n = r.ok()?;
      if n == 0 {
        return None;
      }
      stash.extend_from_slice(&b[..n]);
    }
    let mut frame: Vec<u8> = stash.drain(..total).collect();
    let body_end = 4 + body_len;
    if self.enabled {
      let nonce = self.iv;
      self.bump_iv();
      let cipher = Aes256Gcm::new_from_slice(&self.key[..32]).expect("aes");
      let (msg, tag) = frame.split_at_mut(body_end);
      let (aad, body) = msg.split_at_mut(4);
      let tag_arr: [u8; 16] = tag.try_into().expect("tag");
      cipher
        .decrypt_in_place_detached((&nonce).into(), aad, body, (&tag_arr).into())
        .expect("gcm decrypt");
    }
    let pad_len = usize::from(frame[4]);
    Some(frame[5..body_end - pad_len].to_vec())
  }
}

fn derive_kex_bytes(k_mpint: &[u8], h: &[u8; 32], letter: u8, sid: &[u8], len: usize) -> Vec<u8> {
  let mut out = Vec::new();
  let mut d = Sha256::new();
  d.update(k_mpint);
  d.update(h);
  d.update([letter]);
  d.update(sid);
  out.extend_from_slice(&d.finalize());
  while out.len() < len {
    let mut e = Sha256::new();
    e.update(k_mpint);
    e.update(h);
    e.update(&out);
    out.extend_from_slice(&e.finalize());
  }
  out.truncate(len);
  out
}

struct BridgedCtl {
  remote: PeerEndpoint,
  rx: AsyncRx<mpsc::Ring<StdResult<ControlMsg, CtlError>>>,
  tx: MAsyncTx<mpsc::Ring<Option<ControlMsg>>>,
}

impl ControlChannel for BridgedCtl {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.remote
  }

  async fn send(&self, msg: &ControlMsg) -> mpath_ctl::Result<()> {
    self
      .tx
      .send(Some(msg.clone()))
      .await
      .map_err(|_| CtlError::Closed)
  }

  async fn recv(&self) -> mpath_ctl::Result<ControlMsg> {
    self.rx.recv().await.map_err(|_| CtlError::Closed)?
  }

  async fn close(&self) -> mpath_ctl::Result<()> {
    let _ = self.tx.try_send(None);
    Ok(())
  }
}

async fn run_mock_ssh_msync_session(
  stream: TcpStream,
  host_key: PrivateKey,
  expect_client_pub: ssh_key::PublicKey,
  srv_root: PathBuf,
) -> Void {
  let (mut rd, mut wr) = stream.into_split();
  let v_s = "SSH-2.0-mock_msync_ssh_1.0";
  let (res, _) = wr.write_all(format!("{v_s}\r\n").into_bytes()).await;
  res?;

  let mut stash = Vec::new();
  let v_c = loop {
    if let Some(pos) = stash.iter().position(|&b| b == b'\n') {
      let line: Vec<u8> = stash.drain(..=pos).collect();
      let s = str::from_utf8(&line)?;
      break s.trim_end_matches(&['\r', '\n'][..]).to_string();
    }
    let (r, b) = rd.read(Vec::with_capacity(1024)).await;
    let n = r?;
    stash.extend_from_slice(&b[..n]);
  };

  let mut in_cipher = MockGcmCipher::none();
  let mut out_cipher = MockGcmCipher::none();

  let mut i_s = MockSshBuf::with_msg(20);
  i_s.0.extend_from_slice(&[7u8; 16]);
  i_s.str("curve25519-sha256,kex-strict-s-v00@openssh.com");
  i_s.str("ssh-ed25519");
  i_s.str("aes256-gcm@openssh.com");
  i_s.str("aes256-gcm@openssh.com");
  i_s.str("hmac-sha2-256");
  i_s.str("hmac-sha2-256");
  i_s.str("none");
  i_s.str("none");
  i_s.str("");
  i_s.str("");
  i_s.bool(false);
  i_s.u32(0);

  let (res, _) = wr.write_all(out_cipher.seal(&i_s.0)).await;
  res?;

  let i_c = in_cipher.read_pkt(&mut rd, &mut stash).await.expect("i_c");
  let init_pkt = in_cipher.read_pkt(&mut rd, &mut stash).await.expect("init");
  let q_c = MockReader(&init_pkt[1..]).bytes().to_vec();

  let eph_s = StaticSecret::from([9u8; 32]);
  let q_s = *X25519Public::from(&eph_s).as_bytes();
  let shared = eph_s.diffie_hellman(&X25519Public::from(<[u8; 32]>::try_from(q_c.as_slice())?));
  let mut k_mp = MockSshBuf(Vec::new());
  k_mp.mpint(shared.as_bytes());

  let k_s = host_key.public_key().to_bytes()?;
  let mut hb = MockSshBuf(Vec::new());
  hb.str(&v_c);
  hb.str(v_s);
  hb.bytes(&i_c);
  hb.bytes(&i_s.0);
  hb.bytes(&k_s);
  hb.bytes(&q_c);
  hb.bytes(&q_s);
  hb.0.extend_from_slice(&k_mp.0);
  let h: [u8; 32] = Sha256::digest(&hb.0).into();
  let sig = host_key.try_sign(&h)?;
  let mut sig_blob = Vec::new();
  sig.encode(&mut sig_blob)?;

  let mut reply = MockSshBuf::with_msg(31);
  reply.bytes(&k_s);
  reply.bytes(&q_s);
  reply.bytes(&sig_blob);
  let (res, _) = wr.write_all(out_cipher.seal(&reply.0)).await;
  res?;
  let (res, _) = wr.write_all(out_cipher.seal(&[21])).await;
  res?;
  let _nk = in_cipher.read_pkt(&mut rd, &mut stash).await.expect("nk");

  out_cipher = MockGcmCipher {
    enabled: true,
    key: derive_kex_bytes(&k_mp.0, &h, b'D', &h, 32),
    iv: derive_kex_bytes(&k_mp.0, &h, b'B', &h, 12)
      .try_into()
      .unwrap_or([0; 12]),
  };
  in_cipher = MockGcmCipher {
    enabled: true,
    key: derive_kex_bytes(&k_mp.0, &h, b'C', &h, 32),
    iv: derive_kex_bytes(&k_mp.0, &h, b'A', &h, 12)
      .try_into()
      .unwrap_or([0; 12]),
  };

  let _sreq = in_cipher.read_pkt(&mut rd, &mut stash).await.expect("sreq");
  let mut acc = MockSshBuf::with_msg(6);
  acc.str("ssh-userauth");
  let (res, _) = wr.write_all(out_cipher.seal(&acc.0)).await;
  res?;

  let pk1 = in_cipher.read_pkt(&mut rd, &mut stash).await.expect("pk1");
  let mut pr1 = MockReader(&pk1[1..]);
  let _ = (pr1.str(), pr1.str(), pr1.str());
  let _has_sig = pr1.bool();
  let alg = pr1.str().to_owned();
  let blob = pr1.bytes().to_vec();
  assert_eq!(blob, expect_client_pub.to_bytes()?);

  let mut ok_pkt = MockSshBuf::with_msg(60);
  ok_pkt.str(&alg);
  ok_pkt.bytes(&blob);
  let (res, _) = wr.write_all(out_cipher.seal(&ok_pkt.0)).await;
  res?;

  let _pk2 = in_cipher.read_pkt(&mut rd, &mut stash).await.expect("pk2");
  let (res, _) = wr.write_all(out_cipher.seal(&[52])).await;
  res?;

  let open = in_cipher.read_pkt(&mut rd, &mut stash).await.expect("open");
  let mut or = MockReader(&open[1..]);
  let _ctype = or.str();
  let cli_chan = or.u32();
  let mut conf = MockSshBuf::with_msg(91);
  conf.u32(cli_chan);
  conf.u32(77);
  conf.u32(1024 * 1024);
  conf.u32(32 * 1024);
  let (res, _) = wr.write_all(out_cipher.seal(&conf.0)).await;
  res?;

  let exec = in_cipher.read_pkt(&mut rd, &mut stash).await.expect("exec");
  let mut er = MockReader(&exec[1..]);
  let _rchan = er.u32();
  let _rtype = er.str();
  let _want = er.bool();
  let exec_cmd = er.str().to_owned();

  let mut succ = MockSshBuf::with_msg(99);
  succ.u32(cli_chan);
  let (res, _) = wr.write_all(out_cipher.seal(&succ.0)).await;
  res?;

  if exec_cmd.contains("missing-msync-bin") {
    let mut err_data = MockSshBuf::with_msg(95);
    err_data.u32(cli_chan);
    err_data.u32(1);
    err_data.bytes(b"sh: missing-msync-bin: command not found\n");
    let (res, _) = wr.write_all(out_cipher.seal(&err_data.0)).await;
    res?;

    let mut exit_req = MockSshBuf::with_msg(98);
    exit_req.u32(cli_chan);
    exit_req.str("exit-status");
    exit_req.bool(false);
    exit_req.u32(127);
    let (res, _) = wr.write_all(out_cipher.seal(&exit_req.0)).await;
    res?;

    let mut eof = MockSshBuf::with_msg(96);
    eof.u32(cli_chan);
    let (res, _) = wr.write_all(out_cipher.seal(&eof.0)).await;
    res?;
    return OK;
  }

  let mut pre = MockSshBuf::with_msg(94);
  pre.u32(cli_chan);
  pre.bytes(mpath_ssh::CTL_PRELUDE);
  let (res, _) = wr.write_all(out_cipher.seal(&pre.0)).await;
  res?;

  let (in_tx, in_rx) = mpsc::bounded_async::<StdResult<ControlMsg, CtlError>>(64);
  let (out_tx, out_rx) = mpsc::bounded_async::<Option<ControlMsg>>(64);

  let rx_task = spawn_local(async move {
    let mut stream_buf = Vec::new();
    while let Some(pkt) = in_cipher.read_pkt(&mut rd, &mut stash).await {
      match pkt.first().copied() {
        Some(94) => {
          let mut dr = MockReader(&pkt[1..]);
          let _sid = dr.u32();
          stream_buf.extend_from_slice(dr.bytes());
          while stream_buf.len() >= 4 {
            let flen = u32::from_be_bytes(stream_buf[..4].try_into().expect("flen")) as usize;
            if stream_buf.len() < 4 + flen {
              break;
            }
            let body: Vec<u8> = stream_buf.drain(..4 + flen).skip(4).collect();
            let mut cr = Reader::new(&body);
            if let Ok(msg) = ControlMsg::decode(&mut cr) {
              let _ = in_tx.send(Ok(msg)).await;
            }
          }
        }
        Some(96 | 97) => break,
        _ => {}
      }
    }
    let _ = in_tx.try_send(Err(CtlError::Closed));
  });

  let tx_task = spawn_local(async move {
    let mut scratch = vec![0u8; 4096];
    while let Ok(Some(msg)) = out_rx.recv().await {
      let mut w = Writer::new(&mut scratch);
      if msg.encode(&mut w).is_err() {
        break;
      }
      let len = w.position();
      let mut framed = Vec::with_capacity(4 + len);
      framed.extend_from_slice(&(len as u32).to_be_bytes());
      framed.extend_from_slice(&scratch[..len]);
      let mut pkt = MockSshBuf::with_msg(94);
      pkt.u32(cli_chan);
      pkt.bytes(&framed);
      let (res, _) = wr.write_all(out_cipher.seal(&pkt.0)).await;
      if res.is_err() {
        break;
      }
    }
    let mut exit_req = MockSshBuf::with_msg(98);
    exit_req.u32(cli_chan);
    exit_req.str("exit-status");
    exit_req.bool(false);
    exit_req.u32(0);
    let _ = wr.write_all(out_cipher.seal(&exit_req.0)).await;
  });

  let srv_ctl = BridgedCtl {
    remote: PeerEndpoint::ssh(b"ssh-mock-client"),
    rx: in_rx,
    tx: out_tx.clone(),
  };
  let mut srv_cfg = SyncConfig::new(srv_root);
  srv_cfg.pin_cpu = false;
  let _ = bootstrap_server_over_ctl(&srv_ctl, srv_cfg).await;
  let _ = out_tx.send(None).await;
  let _ = rx_task.await;
  let _ = tx_task.await;
  OK
}

#[test]
fn ssh_control_plane_e2e_sync_and_missing_bin_hint() -> Void {
  let host_key = PrivateKey::from(Ed25519Keypair::from_seed(&[11u8; 32]));
  let client_key = PrivateKey::from(Ed25519Keypair::from_seed(&[22u8; 32]));
  let client_pem = client_key.to_openssh(LineEnding::LF)?.to_string();

  for (case_idx, (push, tcp_only, bin_name)) in [
    (true, false, "msync"),
    (false, true, "msync"),
    (true, false, "missing-msync-bin"),
  ]
  .into_iter()
  .enumerate()
  {
    let local_dir = TempDir::new("ssh-local")?;
    let remote_dir = TempDir::new("ssh-remote")?;
    let sample = make_varied_payload(64 * 1024, (case_idx + 1) as u64);
    if push {
      fs::write(local_dir.path().join("sync.bin"), &sample)?;
    } else {
      fs::write(remote_dir.path().join("sync.bin"), &sample)?;
    }

    let (port_tx, port_rx) = channel();
    let hk = host_key.clone();
    let cp = client_key.public_key().clone();
    let r_dir = remote_dir.path().to_path_buf();
    let srv_thread = thread::spawn(move || -> Void {
      Runtime::new()?.block_on(async move {
        let listener = TcpListener::bind(current_net_core(), "127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let _ = port_tx.send(port);
        let (stream, _) = listener.accept().await?;
        run_mock_ssh_msync_session(stream, hk, cp, r_dir).await
      })
    });

    let ssh_port = port_rx
      .recv_timeout(Duration::from_secs(10))
      .map_err(|err| anyhow!("mock ssh listen timeout: {err}"))?;
    let target = SshTarget {
      host: "127.0.0.1".into(),
      hostname: "127.0.0.1".into(),
      port: ssh_port,
      user: "tester".into(),
      identity_li: Vec::new(),
      host_key_policy: HostKeyPolicy::Insecure,
      known_hosts_path: None,
      proxy_jump_li: Vec::new(),
      request_tty: RequestTty::Auto,
    };
    let mut auth = SshAuthConfig::default();
    auth.inline_key_li = vec![client_pem.clone()];

    let res = run_ssh_sync_with_target(
      &target,
      &auth,
      SshSyncJob {
        local_path: local_dir.path().to_path_buf(),
        remote_path: remote_dir.path().to_string_lossy().into_owned(),
        push,
        remote_bin: bin_name.to_owned(),
        tcp_only,
        common: default_common(),
      },
    );

    if bin_name == "missing-msync-bin" {
      let err = res.expect_err("missing remote binary must fail");
      assert_eq!(err.exit_code(), 127);
      let msg = err.to_string();
      assert!(msg.contains("missing-msync-bin"));
      assert!(msg.contains("--remote-bin"));
    } else {
      let stat = res?;
      assert_eq!(stat.total_files, 1);
      if push {
        assert_eq!(fs::read(remote_dir.path().join("sync.bin"))?, sample);
      } else {
        assert_eq!(fs::read(local_dir.path().join("sync.bin"))?, sample);
      }
    }

    srv_thread
      .join()
      .map_err(|_| anyhow!("mock ssh server panicked"))??;
  }
  OK
}
