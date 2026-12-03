use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::{Path, PathBuf},
  thread,
  time::{Duration, SystemTime, UNIX_EPOCH},
};

use aok::{OK, Void, anyhow};
use hio::{Runtime, chan::oneshot, spawn_local};
use mpath_core::StreamClass;
use msync::{
  ConflictPolicy, Error, Path as WillowPath, SeedPolicy, StandaloneSecretAuth, SubscriptionSession,
  SyncConfig, SyncPathRule, SyncRuleKind, bind_listener, build_io_runtime, load_ignore_rule_li,
  payload_root, run_bidi_sync, run_bidi_sync_blocking, run_pull, run_push, save_ignore_rule_li,
  serve_conn,
};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

struct TempDir(PathBuf);

impl TempDir {
  fn new(label: &str) -> aok::Result<Self> {
    let mut rnd = [0u8; 8];
    getrandom::fill(&mut rnd)?;
    let n = u64::from_le_bytes(rnd);
    let path = temp_dir().join(format!("msync-pol-{label}-{n:016x}"));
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

fn loopback_addr() -> SocketAddr {
  "127.0.0.1:0".parse().expect("valid loopback")
}

/// Tests `.gitignore` enabled vs `respect_gitignore = false`, `.msync.ignore`
/// save/load persistence, and `--subdir` prefix isolation.
#[test]
fn ignore_rules_no_gitignore_and_subdir_scoping() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("ign-srv")?;
    let cli_gi = TempDir::new("ign-cli-gi")?;
    let cli_nogi = TempDir::new("ign-cli-nogi")?;
    let cli_sub = TempDir::new("ign-cli-sub")?;

    fs::create_dir_all(srv_dir.path().join("docs/api"))?;
    fs::create_dir_all(srv_dir.path().join("other"))?;
    fs::write(srv_dir.path().join(".gitignore"), "*.log\ntarget/\n")?;
    fs::write(srv_dir.path().join("docs/api/spec.md"), b"api-spec")?;
    fs::write(
      srv_dir.path().join("docs/api/debug.log"),
      b"ignored-by-gitignore",
    )?;
    fs::write(
      srv_dir.path().join("docs/api/secret.tmp"),
      b"ignored-by-msync",
    )?;
    fs::write(srv_dir.path().join("other/outside.txt"), b"outside-subdir")?;

    // Persist `.msync.ignore` via save_ignore_rule_li and reload via load_ignore_rule_li.
    let rule_li = vec!["*.tmp".to_owned()];
    save_ignore_rule_li(srv_dir.path(), None, &rule_li)?;
    let reloaded = load_ignore_rule_li(srv_dir.path(), None)?;
    assert_eq!(reloaded, rule_li);

    // 1. Default: respect_gitignore = true + .msync.ignore active.
    {
      let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
      srv_cfg.pin_cpu = false;
      let srv_auth = StandaloneSecretAuth::with_node_seed(b"ign-sec", b"srv");
      let mut cli_cfg = SyncConfig::new(cli_gi.path().to_path_buf());
      cli_cfg.pin_cpu = false;
      let cli_auth = StandaloneSecretAuth::with_node_seed(b"ign-sec", b"cli");

      let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
      let peer_addrs = srv_conn.local_addr_li();
      let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });
      let _ = run_pull(peer_addrs, cli_cfg, cli_auth).await?;
      let _ = srv_task
        .await
        .map_err(|_| anyhow!("server task panicked"))??;

      assert!(cli_gi.path().join("docs/api/spec.md").exists());
      assert!(cli_gi.path().join("other/outside.txt").exists());
      assert!(!cli_gi.path().join("docs/api/debug.log").exists());
      assert!(!cli_gi.path().join("docs/api/secret.tmp").exists());
      assert!(!cli_gi.path().join(".msync.ignore").exists());
    }

    // 2. --no-gitignore: debug.log IS synced while .msync.ignore still excludes *.tmp.
    {
      let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
      srv_cfg.pin_cpu = false;
      srv_cfg.respect_gitignore = false;
      let srv_auth = StandaloneSecretAuth::with_node_seed(b"ign-sec", b"srv");
      let mut cli_cfg = SyncConfig::new(cli_nogi.path().to_path_buf());
      cli_cfg.pin_cpu = false;
      cli_cfg.respect_gitignore = false;
      let cli_auth = StandaloneSecretAuth::with_node_seed(b"ign-sec", b"cli");

      let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
      let peer_addrs = srv_conn.local_addr_li();
      let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });
      let _ = run_pull(peer_addrs, cli_cfg, cli_auth).await?;
      let _ = srv_task
        .await
        .map_err(|_| anyhow!("server task panicked"))??;

      assert!(cli_nogi.path().join("docs/api/spec.md").exists());
      assert!(cli_nogi.path().join("docs/api/debug.log").exists());
      assert!(!cli_nogi.path().join("docs/api/secret.tmp").exists());
    }

    // 3. --subdir docs/api: isolates sync strictly to docs/api.
    {
      let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
      srv_cfg.pin_cpu = false;
      let srv_auth = StandaloneSecretAuth::with_node_seed(b"ign-sec", b"srv");
      let mut cli_cfg = SyncConfig::new(cli_sub.path().to_path_buf());
      cli_cfg.pin_cpu = false;
      cli_cfg.subdir = Some(WillowPath::parse("docs/api")?);
      let cli_auth = StandaloneSecretAuth::with_node_seed(b"ign-sec", b"cli");

      let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
      let peer_addrs = srv_conn.local_addr_li();
      let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });
      let _ = run_pull(peer_addrs, cli_cfg, cli_auth).await?;
      let _ = srv_task
        .await
        .map_err(|_| anyhow!("server task panicked"))??;

      assert!(cli_sub.path().join("docs/api/spec.md").exists());
      assert!(!cli_sub.path().join("other/outside.txt").exists());
    }
    OK
  })
}

/// Tests bidirectional sync with `--conflict keep-both` and RO/RW/bad-secret auth.
#[test]
fn bidi_conflict_keep_both_and_auth_enforcement() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("bidi-srv")?;
    let cli_dir = TempDir::new("bidi-cli")?;

    let srv_file = srv_dir.path().join("shared.txt");
    let cli_file = cli_dir.path().join("shared.txt");
    fs::write(&srv_file, b"version-from-server")?;
    fs::write(&cli_file, b"version-from-client")?;
    fs::write(srv_dir.path().join("only_srv.txt"), b"from-srv")?;
    fs::write(cli_dir.path().join("only_cli.txt"), b"from-cli")?;

    // Set server file mtime ahead so server deterministically wins `shared.txt`.
    let future = SystemTime::now() + Duration::from_secs(5);
    let f = fs::OpenOptions::new().write(true).open(&srv_file)?;
    f.set_modified(future)?;

    let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    srv_cfg.conflict_policy = ConflictPolicy::KeepBoth;
    let srv_auth = StandaloneSecretAuth::with_node_seed(b"bidi-secret", b"node-srv");

    let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
    cli_cfg.pin_cpu = false;
    cli_cfg.conflict_policy = ConflictPolicy::KeepBoth;
    let cli_auth = StandaloneSecretAuth::with_node_seed(b"bidi-secret", b"node-cli");

    let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
    let peer_addrs = srv_conn.local_addr_li();
    let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });

    let cli_stats = run_bidi_sync(peer_addrs, cli_cfg, cli_auth).await?;
    let srv_stats = srv_task
      .await
      .map_err(|_| anyhow!("server task panicked"))??;

    assert!(cli_stats.conflict_cnt >= 1);
    assert_eq!(cli_stats.root_digest, srv_stats.root_digest);
    assert_eq!(
      fs::read(cli_dir.path().join("shared.txt"))?,
      b"version-from-server"
    );
    assert_eq!(
      fs::read(srv_dir.path().join("shared.txt"))?,
      b"version-from-server"
    );
    assert_eq!(fs::read(cli_dir.path().join("only_srv.txt"))?, b"from-srv");
    assert_eq!(fs::read(srv_dir.path().join("only_cli.txt"))?, b"from-cli");

    // Verify loser conflict file exists on BOTH peers.
    let cli_conflicts: Vec<_> = fs::read_dir(cli_dir.path())?
      .filter_map(|e| e.ok())
      .filter(|e| e.file_name().to_string_lossy().contains(".sync-conflict-"))
      .collect();
    let srv_conflicts: Vec<_> = fs::read_dir(srv_dir.path())?
      .filter_map(|e| e.ok())
      .filter(|e| e.file_name().to_string_lossy().contains(".sync-conflict-"))
      .collect();
    assert_eq!(cli_conflicts.len(), 1);
    assert_eq!(srv_conflicts.len(), 1);
    assert_eq!(fs::read(cli_conflicts[0].path())?, b"version-from-client");
    assert_eq!(fs::read(srv_conflicts[0].path())?, b"version-from-client");

    // Verify RO secret blocks Push writes while wrong secret fails Auth.
    let ro_srv_auth = StandaloneSecretAuth::with_node_seed(b"bidi-secret", b"node-srv");
    let ro_key = ro_srv_auth.ro_key();
    let ro_cli_auth =
      StandaloneSecretAuth::read_only(ro_key, StandaloneSecretAuth::subspace_from_seed(b"node-ro"));

    let mut srv_cfg2 = SyncConfig::new(srv_dir.path().to_path_buf());
    srv_cfg2.pin_cpu = false;
    let mut cli_cfg2 = SyncConfig::new(cli_dir.path().to_path_buf());
    cli_cfg2.pin_cpu = false;
    fs::write(cli_dir.path().join("ro_attempt.txt"), b"should-fail")?;
    let _ = UNIX_EPOCH;

    let srv_conn2 = bind_listener(loopback_addr(), &srv_cfg2).await?;
    let peer_addrs2 = srv_conn2.local_addr_li();
    let srv_task2 = spawn_local(async move { serve_conn(srv_conn2, srv_cfg2, ro_srv_auth).await });
    let push_res = run_push(peer_addrs2, cli_cfg2, ro_cli_auth).await;
    let srv_res = srv_task2
      .await
      .map_err(|_| anyhow!("server task panicked"))?;
    assert!(
      push_res.is_err() || srv_res.is_err(),
      "expected RO push rejection"
    );
    assert!(!srv_dir.path().join("ro_attempt.txt").exists());

    // Wrong secret fails handshake with Auth error.
    let bad_srv_auth = StandaloneSecretAuth::with_node_seed(b"right-secret", b"s");
    let bad_cli_auth = StandaloneSecretAuth::with_node_seed(b"wrong-secret", b"c");
    let mut srv_cfg3 = SyncConfig::new(srv_dir.path().to_path_buf());
    srv_cfg3.pin_cpu = false;
    let mut cli_cfg3 = SyncConfig::new(cli_dir.path().to_path_buf());
    cli_cfg3.pin_cpu = false;
    let srv_conn3 = bind_listener(loopback_addr(), &srv_cfg3).await?;
    let peer_addrs3 = srv_conn3.local_addr_li();
    let srv_task3 = spawn_local(async move { serve_conn(srv_conn3, srv_cfg3, bad_srv_auth).await });
    let bad_res = run_pull(peer_addrs3, cli_cfg3, bad_cli_auth).await;
    assert!(matches!(bad_res, Err(Error::Auth)));
    let _ = srv_task3.await;
    OK
  })
}

/// Tests metadata-first catalog (`available == 0`), `Smooth` background prefix
/// sync, manual `Highspeed` `fetch_path` + `set_transfer_cc`, `forget_payload`,
/// `SeedPolicy::{Off, Public}` enforcement, and `--watch` incremental delta push.
#[test]
fn metadata_first_prefix_fetch_forget_seed_policy_and_watch() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("sub-srv")?;
    let cli_dir = TempDir::new("sub-cli")?;

    fs::create_dir_all(srv_dir.path().join("docs"))?;
    fs::create_dir_all(srv_dir.path().join("media"))?;
    fs::create_dir_all(srv_dir.path().join("notes"))?;
    fs::write(srv_dir.path().join("docs/guide.txt"), b"docs-guide-payload")?;
    let media_bytes = vec![0x5Au8; 128 * 1024];
    fs::write(srv_dir.path().join("media/video.bin"), &media_bytes)?;
    fs::write(srv_dir.path().join("notes/todo.txt"), b"todo-item")?;

    // 1. SeedPolicy::Off rejects peer ChunkNeed pulls.
    {
      let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
      srv_cfg.pin_cpu = false;
      srv_cfg.seed_policy = SeedPolicy::Off;
      let srv_auth = StandaloneSecretAuth::with_node_seed(b"seed-sec", b"srv");
      let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
      cli_cfg.pin_cpu = false;
      let cli_auth = StandaloneSecretAuth::with_node_seed(b"seed-sec", b"cli");

      let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
      let peer_addrs = srv_conn.local_addr_li();
      let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });
      let pull_res = run_pull(peer_addrs, cli_cfg, cli_auth).await;
      assert!(matches!(pull_res, Err(Error::SeedDenied)));
      let _ = srv_task.await;
    }

    // 2. SeedPolicy::Public: metadata-first connect -> Smooth prefix auto-sync ->
    //    Highspeed fetch -> forget_payload -> --watch live delta push.
    let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    srv_cfg.seed_policy = SeedPolicy::Public;
    let srv_auth = StandaloneSecretAuth::with_node_seed(b"sub-sec", b"srv");

    let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
    cli_cfg.pin_cpu = false;
    cli_cfg.seed_policy = SeedPolicy::Public;
    cli_cfg.rule_li = vec![SyncPathRule::new(
      SyncRuleKind::Prefix,
      WillowPath::parse("docs")?,
    )];
    let cli_auth = StandaloneSecretAuth::with_node_seed(b"sub-sec", b"cli");

    let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
    let peer_addrs = srv_conn.local_addr_li();
    let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });

    let mut session = SubscriptionSession::connect(peer_addrs, cli_cfg, cli_auth).await?;
    let catalog_li = session.browse_catalog(None);
    assert_eq!(catalog_li.len(), 3);
    assert!(
      catalog_li.iter().all(|e| e.available == 0),
      "expected all entries metadata-only (available == 0) right after connect"
    );

    // Background rule sync pulls ONLY `docs/guide.txt` over StreamClass::Smooth.
    let _ = session.run_background_sync().await?;
    assert!(cli_dir.path().join("docs/guide.txt").exists());
    assert!(!cli_dir.path().join("media/video.bin").exists());
    assert!(!cli_dir.path().join("notes/todo.txt").exists());

    let after_bg = session.browse_catalog(None);
    for e in &after_bg {
      if e.entry.path == WillowPath::parse("docs/guide.txt")? {
        assert_eq!(e.available, e.entry.payload_len);
      } else {
        assert_eq!(e.available, 0);
      }
    }

    // Manual on-demand Highspeed fetch + hot CC switch + dehydrate via forget_payload.
    let video_path = WillowPath::parse("media/video.bin")?;
    let _ = session
      .start_fetch(&video_path, StreamClass::Highspeed)
      .await?;
    session
      .set_transfer_cc(&video_path, StreamClass::Smooth)
      .await?;
    while !cli_dir.path().join("media/video.bin").exists() {
      session.drive_once(Duration::from_secs(5)).await?;
    }
    assert_eq!(
      payload_root(&fs::read(cli_dir.path().join("media/video.bin"))?),
      payload_root(&media_bytes)
    );

    assert!(session.forget_payload(&video_path).await?);
    assert!(!cli_dir.path().join("media/video.bin").exists());
    let after_forget = session.browse_catalog(Some(&video_path));
    assert_eq!(after_forget.len(), 1);
    assert_eq!(after_forget[0].available, 0);
    // Remote server copy stays untouched!
    assert!(srv_dir.path().join("media/video.bin").exists());

    // --watch live delta push: create a new file locally and push via push_watch_delta.
    fs::write(
      cli_dir.path().join("docs/live_watch.txt"),
      b"watched-update-v1",
    )?;
    let pushed_cnt = session.push_watch_delta().await?;
    assert!(pushed_cnt >= 1);

    let _cli_stats = session.close().await?;
    let _srv_stats = srv_task
      .await
      .map_err(|_| anyhow!("server task panicked"))??;
    assert_eq!(
      fs::read(srv_dir.path().join("docs/live_watch.txt"))?,
      b"watched-update-v1"
    );
    OK
  })
}

/// Verifies Core-0-pinned `RuntimeBuilder::pin_cpu` + `ComputePool`
/// pinned workers via the blocking sync wrappers (`run_bidi_sync_blocking`).
#[test]
fn pinned_blocking_runtime_smoke() -> Void {
  let srv_dir = TempDir::new("pin-srv")?;
  let cli_dir = TempDir::new("pin-cli")?;
  fs::write(
    srv_dir.path().join("pinned.txt"),
    b"core0-reactor-plus-worker-pool",
  )?;

  let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
  srv_cfg.pin_cpu = true;
  let srv_auth = StandaloneSecretAuth::with_node_seed(b"pin-sec", b"srv");

  let (addr_tx, addr_rx) = oneshot::channel();
  let srv_thread = thread::spawn(move || -> aok::Result<()> {
    let rt = build_io_runtime(true)?;
    rt.block_on(async move {
      let conn = bind_listener(loopback_addr(), &srv_cfg).await?;
      let _ = addr_tx.send(conn.local_addr_li());
      let _ = serve_conn(conn, srv_cfg, srv_auth).await?;
      OK
    })
  });

  let peer_addrs = addr_rx.recv().map_err(|_| anyhow!("addr channel closed"))?;
  let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
  cli_cfg.pin_cpu = true;
  let cli_auth = StandaloneSecretAuth::with_node_seed(b"pin-sec", b"cli");

  let stats = run_bidi_sync_blocking(peer_addrs, cli_cfg, cli_auth)?;
  srv_thread
    .join()
    .map_err(|_| anyhow!("server thread panicked"))??;

  assert_eq!(
    fs::read(cli_dir.path().join("pinned.txt"))?,
    b"core0-reactor-plus-worker-pool"
  );
  assert_eq!(stats.total_files, 1);
  OK
}
