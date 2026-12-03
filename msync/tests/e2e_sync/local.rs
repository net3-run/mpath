//! Loopback sync, CLI and stdio control-channel end-to-end tests.

use std::{
  env::var_os,
  fs,
  net::{TcpListener as StdTcpListener, TcpStream as StdTcpStream},
  path::Path,
  process::Command as ProcessCommand,
  thread,
  time::Duration,
};

use aok::{OK, Void, anyhow};
use hio::Runtime;
use mpath_cc::CongestionMode;
use mpath_ctl::PeerEndpoint;
use mpath_ssh::StdioControlChannel;
use msync::{
  ConflictPolicy, Result as MsyncResult, SyncConfig, SyncMode, SyncSetupReq, SyncStats,
  bootstrap_client_over_ctl, bootstrap_server_over_ctl,
  cli::{PullOpt, PushOpt, ServeOpt, SyncOpt},
  payload_root,
  runner::{run_bidi_cmd, run_pull_cmd, run_push_cmd},
};

use crate::common::{
  TempDir, assert_json_metrics, default_common, make_varied_payload, open_client_pipe_ctl,
  pick_udp_port_base, spawn_serve_once, spawn_serve_thread,
};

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
  // The source scan must also stay read-only: no chunk journal, blobs or lock.
  assert!(
    !src_dir.path().join(".msync").exists(),
    "dry-run must not create .msync/ in the source root"
  );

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
