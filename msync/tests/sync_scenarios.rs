use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::{Path, PathBuf},
  time::{Duration, SystemTime, UNIX_EPOCH},
};

use aok::{OK, Void, anyhow};
use msync::{
  SeedPolicy, StandaloneSecretAuth, SyncConfig, SyncStats, bind_listener, payload_root, run_pull,
  run_push, serve_conn,
};
use qio::{Runtime, spawn_local};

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
    let path = temp_dir().join(format!("msync-test-{label}-{n:016x}"));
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

fn make_random_payload(total: usize, seed: u64) -> Vec<u8> {
  let mut buf = Vec::with_capacity(total);
  let mut x = seed;
  while buf.len() < total {
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    let bytes = x.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes();
    let take = bytes.len().min(total - buf.len());
    buf.extend_from_slice(&bytes[..take]);
  }
  buf
}

fn make_tar_like_payload(total: usize) -> Vec<u8> {
  let unit = b"pub fn process_sync_entry(path: &str, size: u64) -> Result<(), Error> { Ok(()) }\n";
  let mut buf = Vec::with_capacity(total);
  while buf.len() < total {
    let take = unit.len().min(total - buf.len());
    buf.extend_from_slice(&unit[..take]);
  }
  buf
}

fn bump_mtime_future(path: &Path) -> aok::Result<()> {
  let meta = fs::metadata(path)?;
  let cur = meta.modified().unwrap_or_else(|_| SystemTime::now());
  let next = cur.duration_since(UNIX_EPOCH).unwrap_or_default() + Duration::from_secs(2);
  let file = fs::OpenOptions::new().write(true).open(path)?;
  file.set_modified(UNIX_EPOCH + next)?;
  Ok(())
}

fn loopback_addr() -> SocketAddr {
  "127.0.0.1:0".parse().expect("valid loopback")
}

fn mtime_ns(path: &Path) -> aok::Result<u64> {
  let modified = fs::metadata(path)?.modified()?;
  let since = modified.duration_since(UNIX_EPOCH).unwrap_or_default();
  Ok(u64::try_from(since.as_nanos()).unwrap_or(u64::MAX))
}

async fn run_one_pull(srv_dir: &Path, cli_dir: &Path) -> aok::Result<(SyncStats, SyncStats)> {
  let mut srv_cfg = SyncConfig::new(srv_dir.to_path_buf());
  srv_cfg.pin_cpu = false;
  srv_cfg.seed_policy = SeedPolicy::Public;
  let srv_auth = StandaloneSecretAuth::with_node_seed(b"sync-test-secret", b"server-node");

  let mut cli_cfg = SyncConfig::new(cli_dir.to_path_buf());
  cli_cfg.pin_cpu = false;
  let cli_auth = StandaloneSecretAuth::with_node_seed(b"sync-test-secret", b"client-node");

  let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
  let peer_addrs = srv_conn.local_addr_li();
  let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });

  let cli_stats = run_pull(peer_addrs, cli_cfg, cli_auth).await?;
  let srv_stats = srv_task
    .await
    .map_err(|_| anyhow!("server task panicked"))??;
  Ok((srv_stats, cli_stats))
}

/// Scenario 1: Single incompressible `.tar.xz`-like random payload (~4 MiB) skips
/// compression (`Type::Raw`) with exact BLAKE3 match over 4-port QioUdpLink.
#[test]
fn scenario_1_incompressible_tar_xz_raw_passthrough() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("s1-srv")?;
    let cli_dir = TempDir::new("s1-cli")?;

    let mut payload = vec![0xfd, b'7', b'z', b'X', b'Z', 0x00];
    payload.extend_from_slice(&make_random_payload(4 * 1024 * 1024, 0xA1B2_C3D4_E5F6_0708));
    let expected_root = payload_root(&payload);
    fs::write(srv_dir.path().join("archive.tar.xz"), &payload)?;

    let (srv_stats, cli_stats) = run_one_pull(srv_dir.path(), cli_dir.path()).await?;

    let got = fs::read(cli_dir.path().join("archive.tar.xz"))?;
    assert_eq!(got.len(), payload.len());
    assert_eq!(payload_root(&got), expected_root);
    assert_eq!(cli_stats.root_digest, srv_stats.root_digest);
    assert!(
      srv_stats.raw_frame_cnt > 0,
      "expected Raw frames for .tar.xz, got raw={} zstd={}",
      srv_stats.raw_frame_cnt,
      srv_stats.zstd_frame_cnt
    );
    assert!(
      cli_stats.ports_used >= 4,
      "expected 4 UDP ports, got {}",
      cli_stats.ports_used
    );
    OK
  })
}

/// Scenario 2: Single compressible `.tar`-like payload (~4 MiB) triggers
/// `autozstd` compression and delivers byte-exact over 4-port QioUdpLink.
#[test]
fn scenario_2_compressible_tar_autozstd() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("s2-srv")?;
    let cli_dir = TempDir::new("s2-cli")?;

    let payload = make_tar_like_payload(4 * 1024 * 1024);
    let expected_root = payload_root(&payload);
    fs::write(srv_dir.path().join("sources.tar"), &payload)?;

    let (srv_stats, cli_stats) = run_one_pull(srv_dir.path(), cli_dir.path()).await?;

    let got = fs::read(cli_dir.path().join("sources.tar"))?;
    assert_eq!(got.len(), payload.len());
    assert_eq!(payload_root(&got), expected_root);
    assert_eq!(cli_stats.root_digest, srv_stats.root_digest);
    assert!(
      srv_stats.zstd_frame_cnt > 0,
      "expected Zstd frames for .tar"
    );
    assert!(
      srv_stats.compressed_bytes < srv_stats.logical_bytes / 2,
      "expected strong compression ratio: compressed={} logical={}",
      srv_stats.compressed_bytes,
      srv_stats.logical_bytes
    );
    OK
  })
}

/// Scenario 3: Massive small files (600 files across nested dirs) consolidate
/// via `PackBatch` super-slabs with far fewer frames than files.
#[test]
fn scenario_3_massive_small_files_pack_batch() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("s3-srv")?;
    let cli_dir = TempDir::new("s3-cli")?;

    let file_cnt = 600usize;
    let mut expected_hashes = Vec::with_capacity(file_cnt);
    for i in 0..file_cnt {
      let rel = format!("d{:02}/sub{:02}/item_{i:04}.txt", i / 100, (i / 10) % 10);
      let full = srv_dir.path().join(&rel);
      if let Some(p) = full.parent() {
        fs::create_dir_all(p)?;
      }
      let data = format!("small-file-index={i}\n{}", "payload-line-data\n".repeat(48));
      expected_hashes.push((rel, payload_root(data.as_bytes())));
      fs::write(full, data)?;
    }

    let (srv_stats, cli_stats) = run_one_pull(srv_dir.path(), cli_dir.path()).await?;

    assert_eq!(cli_stats.total_files, file_cnt as u64);
    assert_eq!(cli_stats.root_digest, srv_stats.root_digest);
    assert!(
      cli_stats.pack_frame_cnt > 0 && cli_stats.pack_frame_cnt < 30,
      "expected PackBatch consolidation (pack_frame_cnt << {file_cnt}), got {}",
      cli_stats.pack_frame_cnt
    );
    for (rel, expect_root) in expected_hashes {
      let got = fs::read(cli_dir.path().join(&rel))?;
      assert_eq!(payload_root(&got), expect_root, "mismatch on {rel}");
    }
    OK
  })
}

/// Scenario 4: Incremental tail append (64 KiB appended on 4 MiB file) reuses
/// >= 90% of local bytes and sends < 10% wire traffic.
#[test]
fn scenario_4_incremental_tail_append() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("s4-srv")?;
    let cli_dir = TempDir::new("s4-cli")?;

    let base_len = 4 * 1024 * 1024;
    let mut data = make_random_payload(base_len, 0x1234_5678_9ABC_DEF0);
    let target_srv = srv_dir.path().join("blob.bin");
    fs::write(&target_srv, &data)?;

    let (_, first_cli) = run_one_pull(srv_dir.path(), cli_dir.path()).await?;
    assert_eq!(first_cli.logical_bytes, base_len as u64);

    // Append 64 KiB at tail and advance mtime so ScanTree detects the edit.
    let tail = make_random_payload(64 * 1024, 0xFACE_B00C_DEAD_BEEF);
    data.extend_from_slice(&tail);
    let expected_root = payload_root(&data);
    fs::write(&target_srv, &data)?;
    bump_mtime_future(&target_srv)?;

    let (_, second_cli) = run_one_pull(srv_dir.path(), cli_dir.path()).await?;
    let got = fs::read(cli_dir.path().join("blob.bin"))?;
    assert_eq!(got.len(), data.len());
    assert_eq!(payload_root(&got), expected_root);
    assert!(
      second_cli.reused_bytes >= (base_len as u64) * 90 / 100,
      "expected >= 90% reused_bytes, got {} / {}",
      second_cli.reused_bytes,
      base_len
    );
    assert!(
      second_cli.wire_bytes < (base_len as u64) * 10 / 100,
      "expected < 10% wire_bytes, got {}",
      second_cli.wire_bytes
    );
    OK
  })
}

/// Scenario 5: Incremental mid-file insert (64 KiB inserted at 50% offset of
/// 4 MiB file) re-aligns FastCDC boundaries and reuses both before & after halves.
#[test]
fn scenario_5_incremental_mid_file_insert() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("s5-srv")?;
    let cli_dir = TempDir::new("s5-cli")?;

    let base_len = 4 * 1024 * 1024;
    let orig = make_random_payload(base_len, 0x9988_7766_5544_3322);
    let target_srv = srv_dir.path().join("mid.bin");
    fs::write(&target_srv, &orig)?;

    let _ = run_one_pull(srv_dir.path(), cli_dir.path()).await?;

    // Insert 64 KiB right at 50% offset (2 MiB).
    let mid = base_len / 2;
    let insert = make_random_payload(64 * 1024, 0x1122_3344_5566_7788);
    let mut updated = Vec::with_capacity(base_len + insert.len());
    updated.extend_from_slice(&orig[..mid]);
    updated.extend_from_slice(&insert);
    updated.extend_from_slice(&orig[mid..]);
    let expected_root = payload_root(&updated);
    fs::write(&target_srv, &updated)?;
    bump_mtime_future(&target_srv)?;

    let (_, second_cli) = run_one_pull(srv_dir.path(), cli_dir.path()).await?;
    let got = fs::read(cli_dir.path().join("mid.bin"))?;
    assert_eq!(got.len(), updated.len());
    assert_eq!(payload_root(&got), expected_root);
    assert!(
      second_cli.reused_bytes >= (base_len as u64) * 85 / 100,
      "expected >= 85% reused_bytes across mid-file insert, got {} / {}",
      second_cli.reused_bytes,
      base_len
    );
    assert!(
      second_cli.wire_bytes < (base_len as u64) * 15 / 100,
      "expected < 15% wire_bytes across mid-file insert, got {}",
      second_cli.wire_bytes
    );
    OK
  })
}

/// Scenario 6: An unchanged second pull must write back the source mtime (so the
/// next `ChunkCache` lookup hits) and reconcile the whole tree in a single RBSR
/// round with zero payload frames.
#[test]
fn scenario_6_unchanged_secondary_pull_hits_cache() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("s6-srv")?;
    let cli_dir = TempDir::new("s6-cli")?;

    fs::create_dir_all(srv_dir.path().join("nested"))?;
    fs::write(srv_dir.path().join("nested/alpha.txt"), b"alpha-body")?;
    fs::write(srv_dir.path().join("beta.txt"), b"beta-body")?;
    let large = make_tar_like_payload(512 * 1024);
    fs::write(srv_dir.path().join("large.bin"), &large)?;

    let (_, first_cli) = run_one_pull(srv_dir.path(), cli_dir.path()).await?;
    assert!(first_cli.wire_bytes > 0);
    assert_eq!(
      mtime_ns(&cli_dir.path().join("large.bin"))?,
      mtime_ns(&srv_dir.path().join("large.bin"))?,
      "received large file must inherit the source mtime"
    );
    assert_eq!(
      mtime_ns(&cli_dir.path().join("beta.txt"))?,
      mtime_ns(&srv_dir.path().join("beta.txt"))?,
      "received small file must inherit the source mtime"
    );

    let (srv_second, second_cli) = run_one_pull(srv_dir.path(), cli_dir.path()).await?;
    assert_eq!(second_cli.total_files, 3);
    assert_eq!(second_cli.root_digest, srv_second.root_digest);
    assert_eq!(
      second_cli.data_frame_cnt, 0,
      "unchanged tree must send no chunks"
    );
    assert_eq!(
      second_cli.pack_frame_cnt, 0,
      "unchanged tree must send no packs"
    );
    assert_eq!(second_cli.reused_bytes, 0);
    assert!(
      second_cli.wire_bytes < 16 * 1024,
      "unchanged second pull should only exchange control frames, got {} bytes",
      second_cli.wire_bytes
    );
    OK
  })
}

/// Also verify `run_push` works cleanly for pushing local tree to an empty server.
#[test]
fn push_smoke_roundtrip() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("push-srv")?;
    let cli_dir = TempDir::new("push-cli")?;

    let small = b"hello pushed world".to_vec();
    let large = make_tar_like_payload(256 * 1024);
    fs::write(cli_dir.path().join("hello.txt"), &small)?;
    fs::write(cli_dir.path().join("large.bin"), &large)?;

    let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    let srv_auth = StandaloneSecretAuth::with_node_seed(b"push-secret", b"srv");

    let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
    cli_cfg.pin_cpu = false;
    let cli_auth = StandaloneSecretAuth::with_node_seed(b"push-secret", b"cli");

    let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
    let peer_addrs = srv_conn.local_addr_li();
    let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });

    let cli_stats = run_push(peer_addrs, cli_cfg, cli_auth).await?;
    let srv_stats = srv_task
      .await
      .map_err(|_| anyhow!("server task panicked"))??;

    assert_eq!(cli_stats.root_digest, srv_stats.root_digest);
    assert_eq!(fs::read(srv_dir.path().join("hello.txt"))?, small);
    assert_eq!(fs::read(srv_dir.path().join("large.bin"))?, large);
    OK
  })
}
