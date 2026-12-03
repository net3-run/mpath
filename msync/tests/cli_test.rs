use std::{
  cell::Cell,
  env::{temp_dir, var_os},
  fs,
  net::{SocketAddr, UdpSocket},
  path::{Path, PathBuf},
  process::{Command as ProcessCommand, id as process_id},
  sync::mpsc::{Receiver, channel},
  thread,
  time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use aok::{Error as AokError, OK, Void, anyhow};
use autozstd::Level;
use bytes::Bytes;
use clap_args::{ArgAction, arg, clap::Command};
use hio::{spawn_local, time::sleep};
use mpath_cc::CongestionMode;
use mpath_core::StreamClass;
use mpath_link::LinkAddr;
use mpath_ssh::HostKeyPolicy;
use msync::{
  CatalogEntry, ConflictPolicy, Entry, Error, PROTO_VERSION, Path as WillowPath, PayloadDigest,
  Result as MsyncResult, SeedPolicy, StandaloneSecretAuth, StreamFrameMux, SyncAuth, SyncConfig,
  SyncFrame, SyncStats, Timestamp, bind_listener, build_io_runtime, chunk_bytes,
  cli::{CommandOpt, CommonOpt, CompressMode, PushOpt, ServeOpt, build_cli, parse_match},
  encode_manifest_list, encode_wire_frame,
  json::format_stat_json,
  run_pull,
  runner::{build_sync_config, resolve_peer_addr_li, run_push_cmd, run_serve_notify},
};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

thread_local! {
  static TMP_SEQ: Cell<u64> = const { Cell::new(0) };
  static CLI_PORT_CURSOR: Cell<u16> = const { Cell::new(0) };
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
    let path = temp_dir().join(format!("msync-cli-{label}-{pid}-{nanos}-{seq}"));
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

fn pick_udp_port_base(port_cnt: usize) -> aok::Result<u16> {
  let step = u16::try_from(port_cnt.max(1)).unwrap_or(4);
  let mut rand_buf = [0u8; 2];
  let _ = getrandom::fill(&mut rand_buf);
  let jitter = (u16::from_le_bytes(rand_buf) % 240) * 16;
  let seed = 28_000 + (u16::try_from(process_id() % 250).unwrap_or(0) * 16 + jitter) % 3_600;
  for _ in 0..128 {
    let base = CLI_PORT_CURSOR.with(|c| {
      let cur = c.get();
      let start = if (28_000..=31_800).contains(&cur) {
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

type ServeHandle = (
  thread::JoinHandle<MsyncResult<Option<SyncStats>>>,
  Receiver<SocketAddr>,
);

fn spawn_serve_retry(
  port_cnt: usize,
  mut make_opt: impl FnMut(u16) -> ServeOpt + Send,
) -> aok::Result<ServeHandle> {
  for attempt in 0..6 {
    let port = pick_udp_port_base(port_cnt)?;
    let (ready_tx, ready_rx) = channel();
    let opt = make_opt(port);
    let handle = thread::spawn(move || run_serve_notify(opt, Some(ready_tx)));
    match ready_rx.recv_timeout(Duration::from_secs(10)) {
      Ok(_bound) => {
        // Re-wrap first ready addr together with any subsequent session notifications.
        let (fwd_tx, fwd_rx) = channel();
        let _ = fwd_tx.send(_bound);
        thread::spawn(move || {
          while let Ok(addr) = ready_rx.recv() {
            if fwd_tx.send(addr).is_err() {
              break;
            }
          }
        });
        return Ok((handle, fwd_rx));
      }
      Err(_) => {
        let joined = handle
          .join()
          .map_err(|_| anyhow!("serve thread panicked"))?;
        if attempt == 5 {
          return Err(anyhow!(
            "serve failed to bind after retries: {:?}",
            joined.err()
          ));
        }
      }
    }
  }
  unreachable!()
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
    secret: Some("cli-test-secret".to_owned()),
    secret_ro: false,
    secret_file: None,
    insecure_dev_secret: false,
    json: false,
  }
}

fn parse_argv(args: &[&str]) -> MsyncResult<CommandOpt> {
  let root = Command::new("msync")
    .disable_version_flag(true)
    .disable_help_flag(true)
    .arg(arg!(-v --version "show version").action(ArgAction::SetTrue))
    .arg(arg!(--vv "version detail"))
    .arg(arg!(-h --help "print help"));
  let cmd = build_cli(root);
  let matches = cmd
    .try_get_matches_from(args)
    .map_err(|err| Error::InvalidArg(err.to_string()))?;
  parse_match(&matches)
}

#[test]
fn cli_parses_serve_and_shared_flags() -> Void {
  let parsed = parse_argv(&[
    "msync",
    "serve",
    "/tmp/srv",
    "--listen",
    "127.0.0.1:60100",
    "--once",
    "--ports",
    "4",
    "--workers",
    "2",
    "--no-pin",
    "--cc",
    "smooth",
    "--compress",
    "fast",
    "--subdir",
    "docs/api",
    "--no-gitignore",
    "--ignore-file",
    ".custom.ignore",
    "--delete",
    "--conflict",
    "keep-both",
    "--watch",
    "--secret",
    "s3cr3t",
    "--secret-ro",
    "--json",
  ])?;

  let CommandOpt::Serve(opt) = parsed else {
    panic!("expected ServeOpt");
  };
  assert_eq!(opt.dir, PathBuf::from("/tmp/srv"));
  assert_eq!(opt.listen, "127.0.0.1:60100".parse::<SocketAddr>()?);
  assert_eq!(opt.max_session_cnt, Some(1));
  assert_eq!(opt.common.port_cnt, 4);
  assert_eq!(opt.common.tcp_conn_cnt, 3);
  assert_eq!(opt.common.worker_cnt, 2);
  assert!(!opt.common.pin_cpu);
  assert_eq!(opt.common.cc_mode, CongestionMode::Smooth);
  assert_eq!(opt.common.compress, CompressMode::Fast);
  assert_eq!(opt.common.subdir.as_deref(), Some("docs/api"));
  assert!(!opt.common.respect_gitignore);
  assert_eq!(
    opt.common.ignore_file,
    Some(PathBuf::from(".custom.ignore"))
  );
  assert!(opt.common.delete);
  assert_eq!(opt.common.conflict, ConflictPolicy::KeepBoth);
  assert!(opt.common.watch);
  assert!(opt.common.secret_ro);
  assert!(opt.common.json);
  assert!(!format!("{:?}", opt.common).contains("s3cr3t"));
  OK
}

#[test]
fn cli_parses_push_pull_sync_variants() -> Void {
  let push = parse_argv(&[
    "msync",
    "push",
    "/tmp/archive.tar.xz",
    "127.0.0.1:60000",
    "rel/sub",
    "--cc",
    "balanced",
    "--compress",
    "strong",
    "--ports",
    "8",
    "--tcp-conns",
    "6",
    "--json",
  ])?;
  let CommandOpt::Push(push_opt) = push else {
    panic!("expected PushOpt");
  };
  assert_eq!(push_opt.src, PathBuf::from("/tmp/archive.tar.xz"));
  assert_eq!(push_opt.peer, "127.0.0.1:60000");
  assert_eq!(push_opt.common.subdir.as_deref(), Some("rel/sub"));
  assert_eq!(push_opt.common.cc_mode, CongestionMode::Balanced);
  assert_eq!(push_opt.common.compress, CompressMode::Strong);
  assert_eq!(push_opt.common.port_cnt, 8);
  assert_eq!(push_opt.common.tcp_conn_cnt, 6);
  assert!(push_opt.common.json);

  assert!(parse_argv(&["msync", "push", "/tmp/a", "127.0.0.1:60000", "--ports", "0"]).is_err());
  assert!(parse_argv(&["msync", "push", "/tmp/a", "127.0.0.1:60000", "--ports", "9"]).is_err());
  assert!(
    parse_argv(&[
      "msync",
      "push",
      "/tmp/a",
      "127.0.0.1:60000",
      "--tcp-conns",
      "0"
    ])
    .is_err()
  );
  assert!(
    parse_argv(&[
      "msync",
      "push",
      "/tmp/a",
      "127.0.0.1:60000",
      "--tcp-conns",
      "7"
    ])
    .is_err()
  );

  let pull = parse_argv(&[
    "msync",
    "pull",
    "127.0.0.1:60000",
    "/tmp/dst",
    "--compress",
    "off",
    "--no-gitignore",
    "--delete",
  ])?;
  let CommandOpt::Pull(pull_opt) = pull else {
    panic!("expected PullOpt");
  };
  assert_eq!(pull_opt.peer, "127.0.0.1:60000");
  assert_eq!(pull_opt.dst, PathBuf::from("/tmp/dst"));
  assert_eq!(pull_opt.common.compress, CompressMode::Off);
  assert!(!pull_opt.common.respect_gitignore);
  assert!(pull_opt.common.delete);

  let sync = parse_argv(&[
    "msync",
    "sync",
    "/tmp/local",
    "127.0.0.1:60000",
    "--conflict",
    "keep-both",
    "--watch",
    "--compress",
    "fastest",
    "--workers",
    "4",
  ])?;
  let CommandOpt::Sync(sync_opt) = sync else {
    panic!("expected SyncOpt");
  };
  assert_eq!(sync_opt.local_dir, PathBuf::from("/tmp/local"));
  assert_eq!(sync_opt.peer, "127.0.0.1:60000");
  assert_eq!(sync_opt.common.conflict, ConflictPolicy::KeepBoth);
  assert!(sync_opt.common.watch);
  assert_eq!(sync_opt.common.compress, CompressMode::Fastest);
  assert_eq!(sync_opt.common.worker_cnt, 4);
  OK
}

#[test]
fn cli_parses_rsync_ssh_flags_and_server_mode() -> Void {
  let push = parse_argv(&["msync", "-avz", "src/", "alice@vps.example:/data/dst/"])?;
  let CommandOpt::SshTransfer(ssh_push) = push else {
    panic!("expected SshTransfer push");
  };
  assert!(ssh_push.push);
  assert_eq!(ssh_push.src, "src/");
  assert_eq!(ssh_push.dst, "alice@vps.example:/data/dst/");
  assert!(ssh_push.common.verbose);
  assert_eq!(ssh_push.common.compress, CompressMode::Fast);
  assert!(!ssh_push.common.dry_run);
  assert_eq!(ssh_push.remote_bin, "msync");
  assert_eq!(ssh_push.host_key_policy, HostKeyPolicy::AcceptNew);

  let pull = parse_argv(&[
    "msync",
    "-avPn",
    "--exclude",
    "*.log",
    "--exclude",
    "target/",
    "--delete",
    "--tcp-only",
    "-p",
    "2222",
    "-i",
    "/tmp/id_ed25519",
    "--remote-bin",
    "/opt/bin/msync",
    "--strict-host-key",
    "strict",
    "user@host:/srv/app",
    "./local_app",
  ])?;
  let CommandOpt::SshTransfer(ssh_pull) = pull else {
    panic!("expected SshTransfer pull");
  };
  assert!(!ssh_pull.push);
  assert!(ssh_pull.common.verbose);
  assert!(ssh_pull.common.progress);
  assert!(ssh_pull.common.dry_run);
  assert!(ssh_pull.common.delete);
  assert!(ssh_pull.tcp_only);
  assert_eq!(ssh_pull.ssh_port, Some(2222));
  assert_eq!(ssh_pull.identity_li, vec![PathBuf::from("/tmp/id_ed25519")]);
  assert_eq!(ssh_pull.remote_bin, "/opt/bin/msync");
  assert_eq!(ssh_pull.host_key_policy, HostKeyPolicy::Strict);
  assert_eq!(ssh_pull.common.exclude_li, vec!["*.log", "target/"]);

  let srv = parse_argv(&["msync", "--server", "/tmp/dst"])?;
  let CommandOpt::Server(srv_opt) = srv else {
    panic!("expected Server");
  };
  assert_eq!(srv_opt.dir, Some(PathBuf::from("/tmp/dst")));

  assert!(parse_argv(&["msync", "a@h1:/x", "b@h2:/y"]).is_err());
  assert!(parse_argv(&["msync", "./local_a", "./local_b"]).is_err());
  OK
}

#[test]
fn build_sync_config_maps_compress_delete_dry_run_and_exclude() -> Void {
  let CommandOpt::Push(off_opt) = parse_argv(&[
    "msync",
    "push",
    "/tmp/src",
    "127.0.0.1:60000",
    "--compress",
    "off",
    "--delete",
    "--dry-run",
    "--exclude",
    "*.bak",
  ])?
  else {
    panic!("expected PushOpt");
  };
  let off_cfg = build_sync_config(Path::new("/tmp/src"), None, &off_opt.common);
  assert!(off_cfg.compress_disabled);
  assert_eq!(off_cfg.compression_level, None);
  assert!(off_cfg.delete);
  assert!(off_cfg.dry_run);
  assert_eq!(off_cfg.ignore_rule_li, vec!["*.bak"]);

  let CommandOpt::Push(auto_opt) = parse_argv(&["msync", "push", "/tmp/src", "127.0.0.1:60000"])?
  else {
    panic!("expected PushOpt");
  };
  let auto_cfg = build_sync_config(Path::new("/tmp/src"), None, &auto_opt.common);
  assert!(!auto_cfg.compress_disabled);
  assert_eq!(auto_cfg.compression_level, None);
  assert!(!auto_cfg.delete);
  assert!(!auto_cfg.dry_run);

  let CommandOpt::Push(fast_opt) = parse_argv(&[
    "msync",
    "push",
    "/tmp/src",
    "127.0.0.1:60000",
    "--compress",
    "fast",
  ])?
  else {
    panic!("expected PushOpt");
  };
  let fast_cfg = build_sync_config(Path::new("/tmp/src"), None, &fast_opt.common);
  assert!(!fast_cfg.compress_disabled);
  assert_eq!(fast_cfg.compression_level, Some(Level::Fast));
  OK
}

#[test]
fn compress_off_emits_zero_zstd_frames() -> Void {
  let src_dir = TempDir::new("nocomp-src")?;
  let dst_dir = TempDir::new("nocomp-dst")?;
  let payload = vec![b'A'; 512 * 1024];
  fs::write(src_dir.path().join("compressible.txt"), &payload)?;

  let mut srv_common = default_common();
  srv_common.compress = CompressMode::Off;
  let srv_dir = dst_dir.path().to_path_buf();
  let (srv_handle, ready_rx) = spawn_serve_retry(4, move |port| ServeOpt {
    dir: srv_dir.clone(),
    listen: format!("127.0.0.1:{port}").parse().expect("valid"),
    max_session_cnt: Some(1),
    common: srv_common.clone(),
  })?;
  let bound = ready_rx
    .recv_timeout(Duration::from_secs(10))
    .map_err(|err| anyhow!("serve ready timeout: {err}"))?;

  let mut cli_common = default_common();
  cli_common.compress = CompressMode::Off;
  let push_stat = run_push_cmd(PushOpt {
    src: src_dir.path().to_path_buf(),
    peer: bound.to_string(),
    common: cli_common,
  })?;
  let _ = srv_handle
    .join()
    .map_err(|_| anyhow!("serve thread panicked"))??;

  assert_eq!(push_stat.zstd_frame_cnt, 0);
  assert!(push_stat.raw_frame_cnt > 0);
  assert_eq!(fs::read(dst_dir.path().join("compressible.txt"))?, payload);
  OK
}

#[test]
fn delete_flag_propagates_deletions_only_when_enabled() -> Void {
  let src_dir = TempDir::new("del-src")?;
  let dst_dir = TempDir::new("del-dst")?;
  fs::write(src_dir.path().join("keep.txt"), b"keep-data")?;
  fs::write(src_dir.path().join("drop.txt"), b"drop-data")?;

  let srv_dir = dst_dir.path().to_path_buf();
  let (srv_handle, ready_rx) = spawn_serve_retry(4, move |port| ServeOpt {
    dir: srv_dir.clone(),
    listen: format!("127.0.0.1:{port}").parse().expect("valid"),
    max_session_cnt: Some(3),
    common: default_common(),
  })?;

  // 1. Initial push populates both files.
  let bound1 = ready_rx
    .recv_timeout(Duration::from_secs(10))
    .map_err(|err| anyhow!("serve ready #1 timeout: {err}"))?;
  let _ = run_push_cmd(PushOpt {
    src: src_dir.path().to_path_buf(),
    peer: bound1.to_string(),
    common: default_common(),
  })?;
  assert!(dst_dir.path().join("drop.txt").exists());

  // 2. Delete locally and push without --delete: remote copy stays intact.
  fs::remove_file(src_dir.path().join("drop.txt"))?;
  let bound2 = ready_rx
    .recv_timeout(Duration::from_secs(10))
    .map_err(|err| anyhow!("serve ready #2 timeout: {err}"))?;
  let _ = run_push_cmd(PushOpt {
    src: src_dir.path().to_path_buf(),
    peer: bound2.to_string(),
    common: default_common(),
  })?;
  assert!(dst_dir.path().join("drop.txt").exists());

  // 3. Push with --delete: remote copy is removed, keep.txt remains.
  let bound3 = ready_rx
    .recv_timeout(Duration::from_secs(10))
    .map_err(|err| anyhow!("serve ready #3 timeout: {err}"))?;
  let mut del_common = default_common();
  del_common.delete = true;
  let _ = run_push_cmd(PushOpt {
    src: src_dir.path().to_path_buf(),
    peer: bound3.to_string(),
    common: del_common,
  })?;
  let _ = srv_handle
    .join()
    .map_err(|_| anyhow!("serve thread panicked"))??;

  assert!(dst_dir.path().join("keep.txt").exists());
  assert!(!dst_dir.path().join("drop.txt").exists());
  OK
}

#[test]
#[expect(
  clippy::disallowed_methods,
  reason = "test harness releases held UDP socket from an OS thread"
)]
fn serve_retries_transient_addr_in_use() -> Void {
  let src_dir = TempDir::new("rebind-src")?;
  let dst_dir = TempDir::new("rebind-dst")?;
  fs::write(src_dir.path().join("f.txt"), b"rebind")?;

  // Hold a pooled port so the first bind fails with EADDRINUSE, then release it
  // well inside the rebind retry budget to prove the retry loop fires.
  let port = pick_udp_port_base(4)?;
  let held = UdpSocket::bind(("127.0.0.1", port))?;
  let (ready_tx, ready_rx) = channel();
  let srv_dir = dst_dir.path().to_path_buf();
  let srv_handle = thread::spawn(move || {
    run_serve_notify(
      ServeOpt {
        dir: srv_dir,
        listen: format!("127.0.0.1:{port}").parse().expect("valid"),
        max_session_cnt: Some(1),
        common: default_common(),
      },
      Some(ready_tx),
    )
  });
  let hold = thread::spawn(move || {
    thread::sleep(Duration::from_millis(50));
    drop(held);
  });

  let bound = ready_rx
    .recv_timeout(Duration::from_secs(10))
    .map_err(|err| anyhow!("serve ready after addr-in-use retry: {err}"))?;
  hold.join().map_err(|_| anyhow!("hold thread panicked"))?;
  let _ = run_push_cmd(PushOpt {
    src: src_dir.path().to_path_buf(),
    peer: bound.to_string(),
    common: default_common(),
  })?;
  let _ = srv_handle
    .join()
    .map_err(|_| anyhow!("serve thread panicked"))??;

  assert_eq!(fs::read(dst_dir.path().join("f.txt"))?, b"rebind");
  OK
}

#[test]
fn resolve_peer_addr_li_supports_single_entry_and_explicit_port_li() -> Void {
  let single = resolve_peer_addr_li("127.0.0.1:49102")?;
  assert_eq!(single.len(), 1);
  assert_eq!(single[0].to_socket_addr()?.port(), 49_102);

  let explicit = resolve_peer_addr_li("127.0.0.1: 49102, 54311, 38219, 54311, 61004")?;
  let port_li: Vec<u16> = explicit
    .iter()
    .map(|addr| addr.to_socket_addr().expect("valid").port())
    .collect();
  assert_eq!(port_li, vec![49_102, 54_311, 38_219, 61_004]);
  assert!(resolve_peer_addr_li("127.0.0.1:0,54311").is_err());
  assert!(resolve_peer_addr_li("127.0.0.1:49102,0,54311").is_err());
  OK
}

#[test]
fn serve_random_fixed_ports_persist_across_sessions() -> Void {
  let src_dir = TempDir::new("rand-fix-src")?;
  let dst_dir = TempDir::new("rand-fix-dst")?;
  fs::write(src_dir.path().join("a.bin"), vec![0x11u8; 64 * 1024])?;

  let (ready_tx, ready_rx) = channel();
  let srv_dir = dst_dir.path().to_path_buf();
  let srv_handle = thread::spawn(move || {
    run_serve_notify(
      ServeOpt {
        dir: srv_dir,
        listen: "127.0.0.1:0".parse().expect("valid"),
        max_session_cnt: Some(2),
        common: default_common(),
      },
      Some(ready_tx),
    )
  });

  let bound1 = ready_rx
    .recv_timeout(Duration::from_secs(10))
    .map_err(|err| anyhow!("serve ready #1 timeout: {err}"))?;
  assert_ne!(bound1.port(), 0);
  let stat1 = run_push_cmd(PushOpt {
    src: src_dir.path().to_path_buf(),
    peer: bound1.to_string(),
    common: default_common(),
  })?;
  assert!(
    stat1.ports_used >= 4,
    "expected expansion across all 4 random ports, got {}",
    stat1.ports_used
  );

  let bound2 = ready_rx
    .recv_timeout(Duration::from_secs(10))
    .map_err(|err| anyhow!("serve ready #2 timeout: {err}"))?;
  assert_eq!(
    bound2, bound1,
    "OS-assigned entry port must stay fixed across sessions"
  );

  fs::write(src_dir.path().join("b.bin"), vec![0x22u8; 64 * 1024])?;
  let stat2 = run_push_cmd(PushOpt {
    src: src_dir.path().to_path_buf(),
    peer: bound2.to_string(),
    common: default_common(),
  })?;
  assert!(
    stat2.ports_used >= 4,
    "expected session #2 expansion across all 4 ports, got {}",
    stat2.ports_used
  );

  let _ = srv_handle
    .join()
    .map_err(|_| anyhow!("serve thread panicked"))??;
  assert_eq!(
    fs::read(dst_dir.path().join("a.bin"))?,
    vec![0x11u8; 64 * 1024]
  );
  assert_eq!(
    fs::read(dst_dir.path().join("b.bin"))?,
    vec![0x22u8; 64 * 1024]
  );
  OK
}

#[test]
fn json_formatter_contains_all_required_fields() -> Void {
  let stat = SyncStats {
    elapsed_ms: 42,
    total_files: 7,
    logical_bytes: 1024,
    wire_bytes: 512,
    compressed_bytes: 400,
    reused_bytes: 256,
    throughput_mbps: 12.5,
    cc_mode: CongestionMode::Highspeed,
    ports_used: 4,
    loss_retransmits: 1,
    loss_ppm: 250,
    root_digest: PayloadDigest::from_bytes([0xab; 32]),
    pack_frame_cnt: 1,
    data_frame_cnt: 2,
    raw_frame_cnt: 0,
    zstd_frame_cnt: 2,
    conflict_cnt: 0,
    dry_run: false,
    planned_push_li: Vec::new(),
    planned_pull_li: Vec::new(),
    planned_delete_li: Vec::new(),
  };
  let text = format_stat_json(&stat);
  assert!(!text.contains('\n'));
  for key in [
    "\"elapsed_ms\":42",
    "\"total_files\":7",
    "\"logical_bytes\":1024",
    "\"wire_bytes\":512",
    "\"compressed_bytes\":400",
    "\"reused_bytes\":256",
    "\"throughput_mbps\":12.5",
    "\"cc_mode\":\"highspeed\"",
    "\"ports_used\":4",
    "\"loss_retransmits\":1",
    "\"loss_ppm\":250",
    "\"dry_run\":false",
    "\"root_digest\":\"abab",
  ] {
    assert!(text.contains(key), "missing {key} in {text}");
  }
  OK
}

#[test]
fn binary_smoke_version_and_help() -> Void {
  let bin = env!("CARGO_BIN_EXE_msync");
  if var_os("CARGO").is_none() && !Path::new(bin).is_file() {
    return OK;
  }
  for flag in ["-V", "--version", "--vv", "--help"] {
    let out = ProcessCommand::new(bin).arg(flag).output()?;
    assert!(
      out.status.success(),
      "{flag} failed with status {:?}, stderr={}",
      out.status,
      String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.stdout.is_empty(), "expected stdout output for {flag}");
  }
  OK
}

#[test]
fn stall_timeout_flag_parses_and_defaults() -> Void {
  let root = TempDir::new("stall-cli")?;
  let CommandOpt::Push(def_push) = parse_argv(&["msync", "push", "src", "127.0.0.1:60000"])? else {
    return Err(anyhow!("expected push opt"));
  };
  assert_eq!(def_push.common.stall_timeout_secs, 60);
  let def_cfg = build_sync_config(root.path(), None, &def_push.common);
  assert_eq!(def_cfg.stall_timeout, Duration::from_secs(60));

  let CommandOpt::Pull(custom_pull) = parse_argv(&[
    "msync",
    "pull",
    "127.0.0.1:60000",
    "dst",
    "--stall-timeout",
    "15",
  ])?
  else {
    return Err(anyhow!("expected pull opt"));
  };
  assert_eq!(custom_pull.common.stall_timeout_secs, 15);
  assert_eq!(
    build_sync_config(root.path(), None, &custom_pull.common).stall_timeout,
    Duration::from_secs(15)
  );

  let CommandOpt::Push(zero_push) = parse_argv(&[
    "msync",
    "push",
    "src",
    "127.0.0.1:60000",
    "--stall-timeout",
    "0",
  ])?
  else {
    return Err(anyhow!("expected push opt"));
  };
  assert_eq!(zero_push.common.stall_timeout_secs, 0);
  assert_eq!(
    build_sync_config(root.path(), None, &zero_push.common).stall_timeout,
    Duration::ZERO
  );
  OK
}

#[test]
fn stall_watchdog_aborts_frozen_transfer() -> Void {
  let dst_dir = TempDir::new("stall-dst")?;
  let rt = build_io_runtime(false)?;
  let started = Instant::now();

  let res = rt.block_on(async {
    let mut srv_cfg = SyncConfig::new(dst_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    srv_cfg.port_cnt = 1;
    let listener = bind_listener("127.0.0.1:0".parse().expect("valid"), &srv_cfg).await?;
    let bound = listener
      .local_addr_li()
      .first()
      .ok_or_else(|| anyhow!("missing listener address"))?
      .to_socket_addr()?;

    let srv_task = spawn_local(async move {
      let srv_auth = StandaloneSecretAuth::with_node_seed(b"stall-secret", b"stall-srv");
      listener.wait_established(Duration::from_secs(5)).await?;
      let handle = listener.handle();
      let ctrl_tx = handle.open_stream(StreamClass::Control, true).await?;
      let srv_nonce = [0x42u8; 32];
      let srv_subspace = srv_auth.local_subspace();

      let challenge = encode_wire_frame(&SyncFrame::AuthChallenge {
        version: PROTO_VERSION,
        subspace: srv_subspace,
        nonce: srv_nonce,
      })?;
      handle.send(ctrl_tx, challenge, false).await?;

      let mut mux = StreamFrameMux::new();
      let mut client_nonce = None;
      while client_nonce.is_none() {
        let Some(chunk) = handle.recv().await else {
          return Err::<(), AokError>(anyhow!("eof before handshake"));
        };
        for frame in mux.push(chunk.stream, &chunk.data)? {
          if let SyncFrame::HandshakeReq {
            client_nonce: cn, ..
          } = frame
          {
            client_nonce = Some(cn);
          }
        }
      }

      let ack = encode_wire_frame(&SyncFrame::HandshakeAck {
        accepted: true,
        server_subspace: srv_subspace,
        server_proof: srv_auth.make_hello_proof(&client_nonce.expect("nonce"))?,
        seed_policy: SeedPolicy::GroupOnly,
        reason: String::new(),
      })?;
      handle.send(ctrl_tx, ack, false).await?;

      let mut sent_manifest = false;
      while !sent_manifest {
        let Some(chunk) = handle.recv().await else {
          return Err(anyhow!("eof before rbsr"));
        };
        for frame in mux.push(chunk.stream, &chunk.data)? {
          if let SyncFrame::RbsrRangeReq { req_id, .. } = frame {
            let (digest, chunk_li) = chunk_bytes(&[0xabu8; 65_536]);
            let entry = Entry::new(
              srv_subspace,
              WillowPath::parse("stall.bin")?,
              Timestamp::new(1),
              65_536,
              digest,
            );
            let meta = CatalogEntry::live(entry, 65_536, chunk_li).to_sync_meta(1);
            let manifest = encode_manifest_list(&[meta])?;
            let batch = encode_wire_frame(&SyncFrame::ManifestBatch {
              batch_id: 1,
              is_last: true,
              comp_type: 0,
              payload: Bytes::from(manifest),
            })?;
            handle.send(ctrl_tx, batch, false).await?;

            let resp = encode_wire_frame(&SyncFrame::RbsrRangeResp {
              req_id,
              matched: false,
              subslice_li: Vec::new(),
            })?;
            handle.send(ctrl_tx, resp, false).await?;
            sent_manifest = true;
          }
        }
      }

      // Hold the connection open without answering ChunkNeed so the client stalls.
      sleep(Duration::from_secs(10)).await;
      Ok(())
    });

    let mut cfg = SyncConfig::new(dst_dir.path().to_path_buf());
    cfg.port_cnt = 1;
    cfg.worker_cnt = 1;
    cfg.pin_cpu = false;
    cfg.progress = true;
    cfg.io_timeout = Duration::from_secs(30);
    cfg.stall_timeout = Duration::from_secs(2);

    let cli_auth = StandaloneSecretAuth::with_node_seed(b"stall-secret", b"stall-cli");
    let out = run_pull(vec![LinkAddr::from_socket_addr(bound)], cfg, cli_auth).await;
    srv_task.abort();
    Ok::<_, AokError>(out)
  })?;

  let elapsed = started.elapsed();
  match res {
    Err(err @ Error::Stalled { idle_secs, .. }) => {
      assert!(idle_secs >= 2, "expected idle_secs >= 2, got {idle_secs}");
      assert_eq!(err.exit_code(), 4);
      assert!(
        elapsed < Duration::from_secs(8),
        "stall watchdog took too long: {elapsed:?}"
      );
    }
    other => return Err(anyhow!("expected Error::Stalled, got {other:?}")),
  }
  OK
}
