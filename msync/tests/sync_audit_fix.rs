use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::{Path, PathBuf},
  time::{Duration, Instant, UNIX_EPOCH},
};

use aok::{OK, Void, anyhow};
use autozstd::{Choice, Level, Type, decode as autozstd_decode, decode_payload_limit};
use blake3::hash as blake3_hash;
use bytes::Bytes;
use fastcdc::v2020::FastCDC;
use hio::{
  Runtime,
  fs::set_time,
  spawn_local,
  time::{sleep, timeout},
};
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioUdpLink};
use msync::{
  AreaSlice, CatalogEntry, ChunkMeta, ChunkSelection, Compressor, ComputeOutput, ComputePool,
  ComputeTask, ConflictPolicy, Entry, Error, LengthyEntry, PROTO_VERSION, Path as WillowPath,
  PayloadDigest, ReconciliationIndex, ReconciliationRange, SeedPolicy, SessionKey,
  StandaloneSecretAuth, StreamFrameMux, SubspaceId, Summary, SyncAuth, SyncCatalog, SyncConfig,
  SyncEntryMeta, SyncFrame, SyncMode, SyncStats, Timestamp, adaptive_chunk_spec, bind_listener,
  chunk_bytes, chunk_file_streaming, chunk_file_with_avg, chunk_offset_li, decode_chunk_list,
  empty_chunk_li, encode_chunk_list, encode_manifest_list, encode_wire_frame, hash_file_blake3,
  payload_root, run_bidi_sync, run_pull, run_push, serve_conn,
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
    let path = temp_dir().join(format!("msync-fix-{label}-{n:016x}"));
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

fn make_compressible_payload(total: usize) -> Vec<u8> {
  let unit = b"pub fn sync_audit_compressible_unit() -> u64 { 0x1234_5678_9abc_def0 }\n";
  let mut buf = Vec::with_capacity(total);
  while buf.len() < total {
    let take = unit.len().min(total - buf.len());
    buf.extend_from_slice(&unit[..take]);
  }
  buf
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

async fn run_pair(
  srv_cfg: SyncConfig,
  cli_cfg: SyncConfig,
  pull_only: bool,
) -> aok::Result<(SyncStats, SyncStats)> {
  let srv_auth = StandaloneSecretAuth::with_node_seed(b"audit-secret", b"srv-node");
  let cli_auth = StandaloneSecretAuth::with_node_seed(b"audit-secret", b"cli-node");
  let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
  let peer_addrs = srv_conn.local_addr_li();
  let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });
  let cli_stats = if pull_only {
    run_pull(peer_addrs, cli_cfg, cli_auth).await?
  } else {
    run_bidi_sync(peer_addrs, cli_cfg, cli_auth).await?
  };
  let srv_stats = srv_task
    .await
    .map_err(|_| anyhow!("server task panicked"))??;
  Ok((srv_stats, cli_stats))
}

#[test]
fn compress_disabled_writes_raw_only() -> Void {
  let mut comp = Compressor::with_policy(Some(Level::Strong), true);
  assert_eq!(comp.choice(1_000_000), Choice::Off);
  let sample = make_compressible_payload(16 * 1024);
  let (kind, out) = comp.encode_owned(sample.clone(), 1_000_000);
  assert_eq!(kind, Type::Raw);
  assert_eq!(out, sample);

  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("nocomp-srv")?;
    let cli_dir = TempDir::new("nocomp-cli")?;
    let payload = make_compressible_payload(512 * 1024);
    let expected_root = payload_root(&payload);
    fs::write(srv_dir.path().join("sources.tar"), &payload)?;

    let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    srv_cfg.seed_policy = SeedPolicy::Public;
    srv_cfg.compress_disabled = true;

    let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
    cli_cfg.pin_cpu = false;
    cli_cfg.compress_disabled = true;

    let (srv_stats, cli_stats) = run_pair(srv_cfg, cli_cfg, true).await?;
    let got = fs::read(cli_dir.path().join("sources.tar"))?;
    assert_eq!(payload_root(&got), expected_root);
    assert_eq!(cli_stats.root_digest, srv_stats.root_digest);
    assert_eq!(srv_stats.zstd_frame_cnt, 0);
    assert!(srv_stats.raw_frame_cnt > 0);
    OK
  })
}

#[test]
fn delete_flag_controls_baseline_deletion() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("del-srv")?;
    let cli_dir = TempDir::new("del-cli")?;
    fs::write(srv_dir.path().join("keep.txt"), b"keep-data")?;
    fs::write(srv_dir.path().join("drop.txt"), b"drop-data")?;

    // 1. Initial pull populates both peers + baseline.
    {
      let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
      srv_cfg.pin_cpu = false;
      srv_cfg.seed_policy = SeedPolicy::Public;
      let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
      cli_cfg.pin_cpu = false;
      let _ = run_pair(srv_cfg, cli_cfg, true).await?;
    }
    assert!(cli_dir.path().join("drop.txt").exists());

    // 2. Delete on server, sync with delete=false -> additive sync keeps cli copy.
    fs::remove_file(srv_dir.path().join("drop.txt"))?;
    {
      let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
      srv_cfg.pin_cpu = false;
      srv_cfg.seed_policy = SeedPolicy::Public;
      let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
      cli_cfg.pin_cpu = false;
      assert!(!srv_cfg.delete);
      assert!(!cli_cfg.delete);
      let _ = run_pair(srv_cfg, cli_cfg, true).await?;
    }
    assert!(cli_dir.path().join("drop.txt").exists());

    // 3. Sync with srv_cfg.delete = true -> baseline deletion removes cli copy.
    {
      let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
      srv_cfg.pin_cpu = false;
      srv_cfg.seed_policy = SeedPolicy::Public;
      srv_cfg.delete = true;
      let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
      cli_cfg.pin_cpu = false;
      let _ = run_pair(srv_cfg, cli_cfg, false).await?;
    }
    assert!(cli_dir.path().join("keep.txt").exists());
    assert!(!cli_dir.path().join("drop.txt").exists());

    // 4. Push with cli_cfg.delete = true propagates client-side deletion.
    fs::remove_file(cli_dir.path().join("keep.txt"))?;
    {
      let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
      srv_cfg.pin_cpu = false;
      let srv_auth = StandaloneSecretAuth::with_node_seed(b"audit-secret", b"srv-node");
      let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
      cli_cfg.pin_cpu = false;
      cli_cfg.delete = true;
      let cli_auth = StandaloneSecretAuth::with_node_seed(b"audit-secret", b"cli-node");

      let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
      let peer_addrs = srv_conn.local_addr_li();
      let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });
      let _ = run_push(peer_addrs, cli_cfg, cli_auth).await?;
      let _ = srv_task
        .await
        .map_err(|_| anyhow!("server task panicked"))??;
    }
    assert!(!srv_dir.path().join("keep.txt").exists());
    OK
  })
}

#[test]
fn compute_pool_recv_job_preserves_ooo_outputs() -> Void {
  Runtime::new()?.block_on(async {
    let mut pool = ComputePool::new(false, 2, None)?;
    let data_b = make_compressible_payload(128 * 1024);

    let j1 = pool.next_id();
    let j2 = pool.next_id();
    let j3 = pool.next_id();

    pool
      .submit(ComputeTask::CompressBlob {
        job_id: j1,
        tag: 11,
        raw: b"alpha-blob".to_vec(),
      })
      .await?;
    pool
      .submit(ComputeTask::CompressBlob {
        job_id: j2,
        tag: 22,
        raw: data_b,
      })
      .await?;
    pool
      .submit(ComputeTask::CompressBlob {
        job_id: j3,
        tag: 33,
        raw: b"gamma-blob".to_vec(),
      })
      .await?;

    // Receive out of submission order: j3 -> j1 -> j2.
    let out3 = pool.recv_job(j3).await?;
    assert!(matches!(out3, ComputeOutput::CompressBlob { tag: 33, .. }));
    let out1 = pool.recv_job(j1).await?;
    assert!(matches!(out1, ComputeOutput::CompressBlob { tag: 11, .. }));
    let out2 = pool.recv_job(j2).await?;
    assert!(matches!(out2, ComputeOutput::CompressBlob { tag: 22, .. }));
    pool.shutdown();
    OK
  })
}

/// Regression guard for the `finalize_part` invariant: whole-file BLAKE3
/// verification must run on the dedicated scan lane (never inline on Core 0),
/// sharing one worker-local read buffer across empty, small, and large staging
/// files while preserving `DigestMismatch` on tampered content.
#[test]
fn verify_file_blake3_worker_lane_reuses_buffer_and_preserves_error() -> Void {
  Runtime::new()?.block_on(async {
    let dir = TempDir::new("verify-worker")?;
    let empty_path = dir.path().join("empty.bin");
    fs::write(&empty_path, [])?;
    let small_path = dir.path().join("small.bin");
    let small_data = b"msync worker verify".repeat(1024);
    fs::write(&small_path, &small_data)?;
    let large_path = dir.path().join("large.bin");
    let large_data = make_random_payload(20 * 1024 * 1024 + 3, 0x5EED_1234_0002);
    fs::write(&large_path, &large_data)?;

    assert!(
      ComputeTask::VerifyFileBlake3 {
        job_id: 0,
        path: PathBuf::new(),
        expected_root: PayloadDigest::ZERO,
      }
      .is_scan(),
      "VerifyFileBlake3 must be dispatched to the scan lane"
    );

    let mut pool = ComputePool::new(false, 2, None)?;
    let empty_job = pool.next_id();
    let small_job = pool.next_id();
    let large_job = pool.next_id();
    let tampered_job = pool.next_id();
    pool
      .submit(ComputeTask::VerifyFileBlake3 {
        job_id: empty_job,
        path: empty_path,
        expected_root: payload_root(&[]),
      })
      .await?;
    pool
      .submit(ComputeTask::VerifyFileBlake3 {
        job_id: small_job,
        path: small_path.clone(),
        expected_root: payload_root(&small_data),
      })
      .await?;
    pool
      .submit(ComputeTask::VerifyFileBlake3 {
        job_id: large_job,
        path: large_path,
        expected_root: payload_root(&large_data),
      })
      .await?;
    pool
      .submit(ComputeTask::VerifyFileBlake3 {
        job_id: tampered_job,
        path: small_path,
        expected_root: PayloadDigest::ZERO,
      })
      .await?;

    // Out-of-order receipt also exercises `pending` buffering on the scan lane.
    for job_id in [large_job, empty_job, small_job] {
      let out = pool.recv_job(job_id).await?;
      assert!(
        matches!(out, ComputeOutput::VerifyFileBlake3 { job_id: id, result: Ok(()) } if id == job_id),
        "expected successful verification for job {job_id}"
      );
    }
    let out = pool.recv_job(tampered_job).await?;
    assert!(
      matches!(
        out,
        ComputeOutput::VerifyFileBlake3 { job_id: id, result: Err(Error::DigestMismatch) }
          if id == tampered_job
      ),
      "tampered content must surface DigestMismatch"
    );
    assert_eq!(pool.in_flight_job_cnt(), 0);
    pool.shutdown();
    OK
  })
}

/// Regression guard for the `finalize_part` invariant: whole-file BLAKE3
/// verification is dispatched to the dedicated scan lane and reuses a single
/// worker-local read buffer across empty, small, and large staging files, so
/// Core 0 never reads or hashes the file itself. Tampered content must still
/// surface [`Error::DigestMismatch`] with no in-flight job left behind.
#[test]
fn verify_file_blake3_scan_lane_reuses_buffer_and_preserves_error() -> Void {
  Runtime::new()?.block_on(async {
    assert!(
      ComputeTask::VerifyFileBlake3 {
        job_id: 0,
        path: PathBuf::new(),
        expected_root: PayloadDigest::ZERO,
      }
      .is_scan(),
      "VerifyFileBlake3 must be routed to the scan lane, never Core 0"
    );

    let dir = TempDir::new("verify-scan")?;
    let empty_path = dir.path().join("empty.bin");
    fs::write(&empty_path, [])?;
    let small_path = dir.path().join("small.bin");
    let small_data = b"msync scan-lane verify".repeat(512);
    fs::write(&small_path, &small_data)?;
    let large_path = dir.path().join("large.bin");
    let large_data = make_random_payload(8 * 1024 * 1024 + 5, 0x5EED_1234_0042);
    fs::write(&large_path, &large_data)?;

    let mut pool = ComputePool::new(false, 2, None)?;
    let empty_job = pool.next_id();
    let small_job = pool.next_id();
    let large_job = pool.next_id();
    let tampered_job = pool.next_id();
    for (job_id, path, expected_root) in [
      (empty_job, empty_path, payload_root(&[])),
      (small_job, small_path.clone(), payload_root(&small_data)),
      (large_job, large_path, payload_root(&large_data)),
      (tampered_job, small_path, PayloadDigest::ZERO),
    ] {
      pool
        .submit(ComputeTask::VerifyFileBlake3 {
          job_id,
          path,
          expected_root,
        })
        .await?;
    }

    // Out-of-order receipt exercises `pending` buffering on the scan lane too.
    for job_id in [large_job, empty_job, small_job] {
      match pool.recv_job(job_id).await? {
        ComputeOutput::VerifyFileBlake3 { job_id: id, result } if id == job_id => result?,
        _ => return Err(anyhow!("unexpected compute output for job {job_id}")),
      }
    }
    match pool.recv_job(tampered_job).await? {
      ComputeOutput::VerifyFileBlake3 {
        job_id: id,
        result: Err(Error::DigestMismatch),
      } if id == tampered_job => {}
      _ => return Err(anyhow!("tampered content must surface DigestMismatch")),
    }
    assert_eq!(pool.in_flight_job_cnt(), 0);
    pool.shutdown();
    OK
  })
}

#[test]
fn duplicate_and_ooo_data_frames_avoid_digest_mismatch() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("ooo-srv")?;
    let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    let srv_auth = StandaloneSecretAuth::with_node_seed(b"ooo-secret", b"srv");
    let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
    let peer_addrs = srv_conn.local_addr_li();
    let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });

    let cli_auth = StandaloneSecretAuth::with_node_seed(b"ooo-secret", b"cli");
    let link_li = HioUdpLink::bind_pool(loopback_addr(), 4)?;
    let key = SessionKey::dev();
    let secure_li = link_li
      .into_iter()
      .map(|link| key.wrap_udp(link, true))
      .collect();
    let conn = HioMpConn::connect(secure_li, peer_addrs, MpConfig::default())?;
    conn.wait_established(Duration::from_secs(10)).await?;
    let handle = conn.handle();
    let ctrl_tx = handle.open_stream(StreamClass::Control, true).await?;
    let high_tx = handle.open_stream(StreamClass::Highspeed, false).await?;

    let mut mux = StreamFrameMux::new();
    let challenge_nonce = loop {
      let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
      let frames = mux.push(chunk.stream, &chunk.data)?;
      if let Some(SyncFrame::AuthChallenge { nonce, .. }) = frames.into_iter().next() {
        break nonce;
      }
    };

    let mut client_nonce = [0u8; 32];
    getrandom::fill(&mut client_nonce)?;
    let proof = cli_auth.make_hello_proof(&challenge_nonce)?;
    handle
      .send(
        ctrl_tx,
        encode_wire_frame(&SyncFrame::HandshakeReq {
          version: PROTO_VERSION,
          subspace: cli_auth.local_subspace(),
          client_nonce,
          proof,
          scope_prefix: WillowPath::root(),
          mode: SyncMode::Push,
          conflict_policy: ConflictPolicy::Newest,
        })?,
        false,
      )
      .await?;

    loop {
      let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
      let frames = mux.push(chunk.stream, &chunk.data)?;
      if frames
        .into_iter()
        .any(|f| matches!(f, SyncFrame::HandshakeAck { accepted: true, .. }))
      {
        break;
      }
    }

    // Build a multi-chunk payload (~512 KiB -> ~8 FastCDC chunks).
    let payload = make_random_payload(512 * 1024, 0xCAFE_BABE_1234_5678);
    let (root, chunk_li) = chunk_bytes(&payload);
    assert!(chunk_li.len() >= 3, "expected at least 3 chunks");
    let offset_li = chunk_offset_li(&chunk_li);
    let avg_len = u32::try_from(adaptive_chunk_spec(payload.len() as u64).1).unwrap_or(65_536);

    let path = WillowPath::parse("ooo.bin")?;
    let entry = Entry::new(
      cli_auth.local_subspace(),
      path,
      Timestamp::new(1_700_000_000_000_000_000),
      payload.len() as u64,
      root,
    );
    let meta = SyncEntryMeta {
      file_id: 1,
      chunk_avg_len: avg_len,
      lengthy: LengthyEntry::new(entry, payload.len() as u64),
      tombstone: false,
    };
    handle
      .send(
        ctrl_tx,
        encode_wire_frame(&SyncFrame::ManifestBatch {
          batch_id: 1,
          is_last: true,
          comp_type: 0,
          payload: Bytes::from(encode_manifest_list(&[meta])?),
        })?,
        false,
      )
      .await?;

    let req_id = loop {
      let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
      let frames = mux.push(chunk.stream, &chunk.data)?;
      if let Some(SyncFrame::ChunkNeed { req_id, .. }) = frames
        .into_iter()
        .find(|f| matches!(f, SyncFrame::ChunkNeed { .. }))
      {
        break req_id;
      }
    };

    // Send chunks out of order WITH duplicate injections before the final chunk!
    let last_idx = chunk_li.len() - 1;
    let mut order = vec![last_idx, 0, 0, last_idx];
    for idx in 1..last_idx {
      order.push(idx);
      if idx == 1 {
        order.push(1); // duplicate chunk 1
      }
    }

    for idx in order {
      let meta = &chunk_li[idx];
      let off = offset_li[idx];
      let slice = &payload[off as usize..off as usize + meta.len as usize];
      handle
        .send(
          high_tx,
          encode_wire_frame(&SyncFrame::DataFrame {
            req_id,
            file_id: 1,
            chunk_index: u32::try_from(idx).unwrap_or(0),
            offset: off,
            raw_len: meta.len,
            chunk_digest: meta.digest,
            comp_type: 0,
            payload: Bytes::copy_from_slice(slice),
          })?,
          false,
        )
        .await?;
    }

    handle
      .send(
        ctrl_tx,
        encode_wire_frame(&SyncFrame::Done {
          epoch: 1,
          root_digest: root,
          logical_byte_cnt: payload.len() as u64,
          file_cnt: 1,
        })?,
        false,
      )
      .await?;

    loop {
      let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
      let frames = mux.push(chunk.stream, &chunk.data)?;
      if frames
        .into_iter()
        .any(|f| matches!(f, SyncFrame::Done { .. }))
      {
        break;
      }
    }

    let _ = handle.close().await;
    let srv_stats = srv_task
      .await
      .map_err(|_| anyhow!("server task panicked"))??;
    let got = fs::read(srv_dir.path().join("ooo.bin"))?;
    assert_eq!(got, payload);
    assert_eq!(srv_stats.total_files, 1);
    OK
  })
}

/// Verifies `ComputePool::in_flight_job_cnt()` tracks burst backlog and drains cleanly to 0.
#[test]
fn compute_pool_in_flight_backpressure_drains_cleanly() -> Void {
  Runtime::new()?.block_on(async {
    let mut pool = ComputePool::new(false, 2, None)?;
    assert_eq!(pool.worker_cnt(), 2);
    assert_eq!(pool.in_flight_job_cnt(), 0);

    // Slow network estimate would pick high Zstd levels unless backpressure kicks in.
    pool.set_net_speed_bps(256 * 1024);
    let raw = vec![0xA5u8; 64 * 1024];
    let job_cnt = 16usize;
    let mut max_seen = 0usize;
    for idx in 0..job_cnt {
      let job_id = pool.next_id();
      pool
        .submit(ComputeTask::CompressBlob {
          job_id,
          tag: u32::try_from(idx).unwrap_or(0),
          raw: raw.clone(),
        })
        .await?;
      max_seen = max_seen.max(pool.in_flight_job_cnt());
    }
    assert!(
      max_seen > 0,
      "expected in_flight_job_cnt to track queued burst"
    );

    for _ in 0..job_cnt {
      let out = pool.recv().await?;
      assert!(matches!(out, ComputeOutput::CompressBlob { .. }));
    }
    assert_eq!(
      pool.in_flight_job_cnt(),
      0,
      "in_flight_job_cnt must return to 0 after draining all outputs"
    );
    pool.shutdown();
    OK
  })
}

#[test]
fn chunk_selection_bitmask_rejects_oversized_and_mismatched_masks() -> Void {
  use mpath_codec::{Decode, Encode, Reader, Writer};
  use msync::ChunkSelection;

  // 1. total_chunk_cnt above MAX_BITMASK_CHUNK_CNT (16_777_216) must fail decode.
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.u8(0)?;
    w.u32_be(16_777_217)?;
    <&[u8]>::encode(&b"".as_slice(), &mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  assert!(ChunkSelection::decode(&mut r).is_err());

  // 2. Mismatched mask length (16 chunks expect 2 bytes, got 1 byte or 3 bytes).
  for bad_len in [1usize, 3] {
    let bad = vec![0xFFu8; bad_len];
    let len = {
      let mut w = Writer::new(&mut buf);
      w.u8(0)?;
      w.u32_be(16)?;
      <&[u8]>::encode(&bad.as_slice(), &mut w)?;
      w.position()
    };
    let mut r = Reader::new(&buf[..len]);
    assert!(ChunkSelection::decode(&mut r).is_err());
  }

  // 3. Valid bitmask round-trip and index expansion.
  let valid = ChunkSelection::from_missing(&[0, 3, 9, 15], 16);
  let len = {
    let mut w = Writer::new(&mut buf);
    valid.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let decoded = ChunkSelection::decode(&mut r)?;
  assert!(r.is_empty());
  assert_eq!(decoded.to_index_li(), vec![0, 3, 9, 15]);
  OK
}

#[test]
fn reserved_names_case_insensitive_and_symlink_escape_rejected() -> Void {
  use msync::is_reserved_name;

  assert!(is_reserved_name(".git"));
  assert!(is_reserved_name(".GIT"));
  assert!(is_reserved_name(".GiT"));
  assert!(is_reserved_name(".msync"));
  assert!(is_reserved_name(".MSYNC"));
  assert!(is_reserved_name(".Msync.Ignore"));
  assert!(is_reserved_name(".MSYNC.PART.0001.bin"));
  assert!(!is_reserved_name("git.txt"));
  assert!(!is_reserved_name("readme.md"));

  #[cfg(unix)]
  {
    use std::os::unix::fs::symlink;

    use msync::rel_to_fs_path;

    let root = TempDir::new("sym-root")?;
    let outside = TempDir::new("sym-out")?;
    fs::write(outside.path().join("secret.txt"), b"top-secret")?;
    symlink(outside.path(), root.path().join("esc"))?;

    assert!(matches!(
      rel_to_fs_path(root.path(), "esc"),
      Err(Error::PathEscape)
    ));
    assert!(matches!(
      rel_to_fs_path(root.path(), "esc/secret.txt"),
      Err(Error::PathEscape)
    ));
    let safe = rel_to_fs_path(root.path(), "normal/file.txt")?;
    assert!(safe.ends_with("normal/file.txt"));
  }
  OK
}

#[test]
fn dir_confinement_rejects_escape_over_ctl_and_resolve() -> Void {
  use std::net::{IpAddr, Ipv4Addr};

  use hio::{
    chan::{AsyncRx, MAsyncTx, mpsc},
    sync::Mutex,
  };
  use mpath_cc::CongestionMode;
  use mpath_ctl::{ControlChannel, ControlMsg, Error as CtlError, PeerEndpoint};
  use msync::{
    SyncSetupReq, bootstrap_client_over_ctl, bootstrap_server_over_ctl, resolve_server_root,
  };

  struct MemCtl {
    ep: PeerEndpoint,
    tx: MAsyncTx<mpsc::Ring<ControlMsg>>,
    rx: Mutex<AsyncRx<mpsc::Ring<ControlMsg>>>,
  }

  impl ControlChannel for MemCtl {
    fn remote_endpoint(&self) -> &PeerEndpoint {
      &self.ep
    }

    async fn send(&self, msg: &ControlMsg) -> mpath_ctl::Result<()> {
      self
        .tx
        .send(msg.clone())
        .await
        .map_err(|_| CtlError::Closed)
    }

    async fn recv(&self) -> mpath_ctl::Result<ControlMsg> {
      self
        .rx
        .lock()
        .await
        .recv()
        .await
        .map_err(|_| CtlError::Closed)
    }

    async fn close(&self) -> mpath_ctl::Result<()> {
      Ok(())
    }
  }

  let sandbox = TempDir::new("dir-jail")?;
  let outside = TempDir::new("dir-out")?;

  // 1. Synchronous `resolve_server_root` containment checks.
  assert_eq!(
    resolve_server_root(sandbox.path(), "")?,
    sandbox.path().to_path_buf()
  );
  assert_eq!(
    resolve_server_root(sandbox.path(), "sub/dir")?,
    sandbox.path().join("sub").join("dir")
  );
  assert!(matches!(
    resolve_server_root(sandbox.path(), "../outside"),
    Err(Error::PathEscape)
  ));
  assert!(matches!(
    resolve_server_root(sandbox.path(), "/etc/passwd"),
    Err(Error::PathEscape)
  ));
  assert!(matches!(
    resolve_server_root(
      sandbox.path(),
      outside.path().to_str().ok_or_else(|| anyhow!("utf8"))?
    ),
    Err(Error::PathEscape)
  ));

  #[cfg(unix)]
  {
    use std::os::unix::fs::symlink;
    symlink(outside.path(), sandbox.path().join("sym_out"))?;
    assert!(matches!(
      resolve_server_root(sandbox.path(), "sym_out/inner"),
      Err(Error::PathEscape)
    ));
  }

  // 2. End-to-end `bootstrap_server_over_ctl` + `bootstrap_client_over_ctl` escape rejection.
  let cli_dir = TempDir::new("ctl-jail-cli")?;
  let jail_root = sandbox.path().to_path_buf();
  let cli_root = cli_dir.path().to_path_buf();
  let escape_req_path = outside
    .path()
    .to_str()
    .ok_or_else(|| anyhow!("utf8"))?
    .to_owned();

  Runtime::new()?.block_on(async move {
    let (c2s_tx, c2s_rx) = mpsc::bounded_async::<ControlMsg>(8);
    let (s2c_tx, s2c_rx) = mpsc::bounded_async::<ControlMsg>(8);
    let cli_ctl = MemCtl {
      ep: PeerEndpoint::ssh(b"srv"),
      tx: c2s_tx,
      rx: Mutex::new(s2c_rx),
    };
    let srv_ctl = MemCtl {
      ep: PeerEndpoint::ssh(b"cli"),
      tx: s2c_tx,
      rx: Mutex::new(c2s_rx),
    };

    let mut srv_cfg = SyncConfig::new(jail_root);
    srv_cfg.pin_cpu = false;
    let mut cli_cfg = SyncConfig::new(cli_root);
    cli_cfg.pin_cpu = false;
    cli_cfg.mode = SyncMode::Push;

    let req = SyncSetupReq {
      mode: SyncMode::Push,
      remote_path: escape_req_path,
      port_cnt: 2,
      tcp_conn_cnt: 3,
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
      secret: [0x33; 32],
      peer_visible_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
    };

    let srv_task = spawn_local(async move { bootstrap_server_over_ctl(&srv_ctl, srv_cfg).await });
    let cli_res = bootstrap_client_over_ctl(
      &cli_ctl,
      Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
      cli_cfg,
      req,
    )
    .await;
    let srv_res = srv_task
      .await
      .map_err(|_| anyhow!("bootstrap server task panicked"))?;
    assert!(
      matches!(srv_res, Err(Error::PathEscape)),
      "expected server PathEscape, got: {srv_res:?}"
    );
    assert!(
      matches!(cli_res, Err(Error::Permission(_))),
      "expected client Permission ack failure, got: {cli_res:?}"
    );
    OK
  })
}

#[test]
fn bootstrap_over_ctl_transfers_over_aead256() -> Void {
  use std::net::{IpAddr, Ipv4Addr};

  use hio::{
    chan::{AsyncRx, MAsyncTx, mpsc},
    sync::Mutex,
  };
  use mpath_cc::CongestionMode;
  use mpath_ctl::{ControlChannel, ControlMsg, Error as CtlError, PeerEndpoint};
  use msync::{SyncSetupReq, bootstrap_client_over_ctl, bootstrap_server_over_ctl};

  struct CtlPipe {
    ep: PeerEndpoint,
    tx: MAsyncTx<mpsc::Ring<ControlMsg>>,
    rx: Mutex<AsyncRx<mpsc::Ring<ControlMsg>>>,
  }

  impl ControlChannel for CtlPipe {
    fn remote_endpoint(&self) -> &PeerEndpoint {
      &self.ep
    }

    async fn send(&self, msg: &ControlMsg) -> mpath_ctl::Result<()> {
      self
        .tx
        .send(msg.clone())
        .await
        .map_err(|_| CtlError::Closed)
    }

    async fn recv(&self) -> mpath_ctl::Result<ControlMsg> {
      self
        .rx
        .lock()
        .await
        .recv()
        .await
        .map_err(|_| CtlError::Closed)
    }

    async fn close(&self) -> mpath_ctl::Result<()> {
      Ok(())
    }
  }

  let srv_dir = TempDir::new("aead-srv")?;
  let cli_dir = TempDir::new("aead-cli")?;
  let small_data = b"small payload over aes-256-gcm data plane".to_vec();
  let large_data = make_random_payload(192 * 1024, 0xAEAD_0256_1234_5678);
  fs::create_dir_all(cli_dir.path().join("nested"))?;
  fs::write(cli_dir.path().join("nested/small.txt"), &small_data)?;
  fs::write(cli_dir.path().join("large.bin"), &large_data)?;

  let srv_root = srv_dir.path().to_path_buf();
  let cli_root = cli_dir.path().to_path_buf();
  Runtime::new()?.block_on(async move {
    let (c2s_tx, c2s_rx) = mpsc::bounded_async::<ControlMsg>(16);
    let (s2c_tx, s2c_rx) = mpsc::bounded_async::<ControlMsg>(16);
    let cli_ctl = CtlPipe {
      ep: PeerEndpoint::ssh(b"srv"),
      tx: c2s_tx,
      rx: Mutex::new(s2c_rx),
    };
    let srv_ctl = CtlPipe {
      ep: PeerEndpoint::ssh(b"cli"),
      tx: s2c_tx,
      rx: Mutex::new(c2s_rx),
    };

    let mut srv_cfg = SyncConfig::new(srv_root.clone());
    srv_cfg.pin_cpu = false;
    let mut cli_cfg = SyncConfig::new(cli_root);
    cli_cfg.pin_cpu = false;
    cli_cfg.mode = SyncMode::Push;

    let req = SyncSetupReq {
      mode: SyncMode::Push,
      remote_path: ".".to_owned(),
      port_cnt: 2,
      tcp_conn_cnt: 2,
      cc_mode: CongestionMode::Highspeed,
      delete: false,
      dry_run: false,
      conflict_policy: ConflictPolicy::Newest,
      tcp_only: false,
      compress_disabled: false,
      compression_level_u8: None,
      respect_gitignore: true,
      exclude_li: Vec::new(),
      subdir: None,
      secret: [0x7A; 32],
      peer_visible_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
    };

    let srv_task = spawn_local(async move { bootstrap_server_over_ctl(&srv_ctl, srv_cfg).await });
    let cli_stats = bootstrap_client_over_ctl(
      &cli_ctl,
      Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
      cli_cfg,
      req,
    )
    .await?;
    let srv_stats = srv_task
      .await
      .map_err(|_| anyhow!("bootstrap server task panicked"))??;

    assert_eq!(cli_stats.root_digest, srv_stats.root_digest);
    assert_eq!(
      payload_root(&fs::read(srv_dir.path().join("nested/small.txt"))?),
      payload_root(&small_data)
    );
    assert_eq!(
      payload_root(&fs::read(srv_dir.path().join("large.bin"))?),
      payload_root(&large_data)
    );
    OK
  })
}

#[test]
fn flat_path_ordering_and_rbsr_matches_linear_scan() -> Void {
  use std::num::NonZeroU8;

  // Component-wise ordering keeps directory children before sibling names containing `-` or `.`.
  let p_a = WillowPath::parse("a")?;
  let p_az = WillowPath::parse("a/z")?;
  let p_ah = WillowPath::parse("a-b")?;
  assert!(p_a < p_az);
  assert!(p_az < p_ah);
  assert!(WillowPath::parse("a/b")? < WillowPath::parse("a/b-c")?);
  assert!(p_a.is_prefix_of(&p_az));
  assert!(!p_a.is_prefix_of(&p_ah));

  let sub_a = SubspaceId::from_bytes([0x11; 32]);
  let mut catalog = SyncCatalog::new();
  catalog.put(CatalogEntry::live(
    Entry::new(
      sub_a,
      p_a.clone(),
      Timestamp::new(10),
      5,
      PayloadDigest::hash(b"1"),
    ),
    5,
    empty_chunk_li(),
  ));
  catalog.put(CatalogEntry::live(
    Entry::new(
      sub_a,
      p_az.clone(),
      Timestamp::new(20),
      6,
      PayloadDigest::hash(b"2"),
    ),
    6,
    empty_chunk_li(),
  ));
  catalog.put(CatalogEntry::live(
    Entry::new(
      sub_a,
      p_ah.clone(),
      Timestamp::new(30),
      7,
      PayloadDigest::hash(b"3"),
    ),
    7,
    empty_chunk_li(),
  ));
  let prefixed: Vec<WillowPath> = catalog
    .iter_prefix(&p_a)
    .map(|e| e.lengthy.entry.path.clone())
    .collect();
  assert_eq!(prefixed, vec![p_a, p_az]);

  // 2,000-entry insert/update/remove stress comparing flat catalog summaries and splits vs linear folding.
  let mut tree = SyncCatalog::new();
  let base_ts = 1_700_000_000_000u64;
  for idx in 0..2_000u64 {
    let dir = idx % 17;
    let p = WillowPath::parse(&format!("dir_{dir:02}/file_{idx:04}.dat"))?;
    let e = Entry::new(
      sub_a,
      p,
      Timestamp::new(base_ts + (idx % 251) * 10 + idx / 251),
      idx + 1,
      PayloadDigest::hash(&idx.to_le_bytes()),
    );
    tree.put(CatalogEntry::live(e, idx + 1, empty_chunk_li()));
  }
  for idx in (0..2_000u64).step_by(10) {
    let dir = idx % 17;
    let p = WillowPath::parse(&format!("dir_{dir:02}/file_{idx:04}.dat"))?;
    let e = Entry::new(
      sub_a,
      p,
      Timestamp::new(base_ts + 9999 + idx),
      idx + 101,
      PayloadDigest::hash(&idx.to_be_bytes()),
    );
    tree.put(CatalogEntry::live(e, idx + 101, empty_chunk_li()));
  }
  for idx in (3..2_000u64).step_by(20) {
    let dir = idx % 17;
    let p = WillowPath::parse(&format!("dir_{dir:02}/file_{idx:04}.dat"))?;
    tree.remove(&p);
  }

  let check_slice = |cat: &SyncCatalog, slice: &AreaSlice| {
    let got_sum = cat.summarise_slice(slice);
    let mut expect_sum = Summary::neutral();
    let all_entries: Vec<CatalogEntry> = cat
      .iter()
      .map(|(_, e)| e.clone())
      .filter(|e| slice.includes_entry(&e.lengthy.entry))
      .collect();
    for item in &all_entries {
      expect_sum.combine_in_place(&item.summary());
    }
    assert_eq!(got_sum, expect_sum);

    let splits = cat.split_slice(slice, NonZeroU8::new(16).expect("nonzero"));
    let mut combined = Summary::neutral();
    let mut covered = 0u64;
    for (subslice, subsum) in &splits {
      let linear_sub = cat.slice_entry_li(subslice);
      let mut check = Summary::neutral();
      for e in &linear_sub {
        check.combine_in_place(&e.summary());
      }
      assert_eq!(subsum, &check);
      covered += subsum.count;
      combined.combine_in_place(subsum);
    }
    assert_eq!(covered, expect_sum.count);
    assert_eq!(combined, expect_sum);
  };

  let full_slice = AreaSlice {
    subspace: Some(sub_a),
    path_prefix: WillowPath::root(),
    range: ReconciliationRange {
      start: ReconciliationIndex {
        timestamp: Timestamp::ZERO,
        path: WillowPath::root(),
        subspace: SubspaceId::MIN,
      },
      end: None,
    },
  };
  check_slice(&tree, &full_slice);

  let mid_slice = AreaSlice {
    subspace: None,
    path_prefix: WillowPath::parse("dir_05")?,
    range: ReconciliationRange {
      start: ReconciliationIndex {
        timestamp: Timestamp::new(base_ts + 500),
        path: WillowPath::root(),
        subspace: SubspaceId::MIN,
      },
      end: Some(ReconciliationIndex {
        timestamp: Timestamp::new(base_ts + 2000),
        path: WillowPath::root(),
        subspace: SubspaceId::MIN,
      }),
    },
  };
  check_slice(&tree, &mid_slice);

  // Mixed subspaces exercises filtered fallback cleanly.
  let sub_b = SubspaceId::from_bytes([0x22; 32]);
  tree.put(CatalogEntry::live(
    Entry::new(
      sub_b,
      WillowPath::parse("dir_05/other.bin")?,
      Timestamp::new(base_ts + 900),
      42,
      PayloadDigest::hash(b"b"),
    ),
    42,
    empty_chunk_li(),
  ));
  check_slice(&tree, &full_slice);
  check_slice(&tree, &mid_slice);
  OK
}

#[test]
fn batch_put_matches_sorted_from_entry_li() -> Void {
  let sub = SubspaceId::from_bytes([0x22; 32]);
  let mut entry_li = Vec::new();
  for idx in 0..64u64 {
    let path = WillowPath::parse(&format!("dir/f{idx:02}"))?;
    entry_li.push(CatalogEntry::live(
      Entry::new(
        sub,
        path,
        Timestamp::new(idx),
        8,
        PayloadDigest::hash(&idx.to_be_bytes()),
      ),
      8,
      empty_chunk_li(),
    ));
  }
  let expect = SyncCatalog::from_entry_li(entry_li.clone());
  let mut actual = SyncCatalog::new();
  actual.put_li(entry_li);
  let expect_path_li: Vec<_> = expect.iter().map(|(path, _)| path.clone()).collect();
  let actual_path_li: Vec<_> = actual.iter().map(|(path, _)| path.clone()).collect();
  assert_eq!(actual_path_li, expect_path_li);
  assert_eq!(actual.len(), expect.len());
  let slice = AreaSlice {
    subspace: None,
    path_prefix: WillowPath::root(),
    range: ReconciliationRange {
      start: ReconciliationIndex {
        timestamp: Timestamp::ZERO,
        path: WillowPath::root(),
        subspace: SubspaceId::MIN,
      },
      end: None,
    },
  };
  assert_eq!(
    actual.summarise_slice(&slice),
    expect.summarise_slice(&slice)
  );
  OK
}

#[test]
fn exclude_dir_pruning_and_gitignore_negation_precedence() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("neg-srv")?;
    let cli_dir = TempDir::new("neg-cli")?;

    fs::write(srv_dir.path().join(".gitignore"), "*.log\nignored_dir/\n")?;
    fs::create_dir_all(srv_dir.path().join("sub"))?;
    fs::write(srv_dir.path().join("sub/.gitignore"), "!important.log\n")?;
    fs::write(srv_dir.path().join("sub/important.log"), b"keep-negated")?;
    fs::write(srv_dir.path().join("sub/debug.log"), b"drop-log")?;

    fs::create_dir_all(srv_dir.path().join("ignored_dir"))?;
    fs::write(srv_dir.path().join("ignored_dir/.gitignore"), "!a.txt\n")?;
    fs::write(
      srv_dir.path().join("ignored_dir/a.txt"),
      b"under-ignored-dir",
    )?;

    fs::create_dir_all(srv_dir.path().join("build"))?;
    fs::write(srv_dir.path().join("build/release.bin"), b"keep-release")?;
    fs::write(srv_dir.path().join("build/tmp.o"), b"drop-tmp")?;

    fs::create_dir_all(srv_dir.path().join("node_modules/pkg"))?;
    fs::write(
      srv_dir.path().join("node_modules/pkg/index.js"),
      b"drop-node-modules",
    )?;

    let rules = vec![
      "build/*".to_owned(),
      "!build/release.bin".to_owned(),
      "node_modules/".to_owned(),
    ];

    let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    srv_cfg.seed_policy = SeedPolicy::Public;
    srv_cfg.ignore_rule_li = rules.clone();

    let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
    cli_cfg.pin_cpu = false;
    cli_cfg.ignore_rule_li = rules;

    let _ = run_pair(srv_cfg, cli_cfg, true).await?;

    assert_eq!(
      fs::read(cli_dir.path().join("sub/important.log"))?,
      b"keep-negated"
    );
    assert_eq!(
      fs::read(cli_dir.path().join("build/release.bin"))?,
      b"keep-release"
    );
    assert!(!cli_dir.path().join("sub/debug.log").exists());
    assert!(!cli_dir.path().join("ignored_dir/a.txt").exists());
    assert!(!cli_dir.path().join("build/tmp.o").exists());
    assert!(!cli_dir.path().join("node_modules/pkg/index.js").exists());
    OK
  })
}

#[test]
fn adaptive_40gib_chunk_spec_streaming_cutter_and_parallel_blake3() -> Void {
  // 1. 40 GiB adapts to 4 MiB average chunks -> ~10,240 x 20B signatures (~205 KiB < 1 MiB).
  let forty_gib = 40u64 * 1024 * 1024 * 1024;
  assert_eq!(
    adaptive_chunk_spec(forty_gib),
    (1_048_576, 4_194_304, 8_388_608)
  );
  let sig_li: Vec<ChunkMeta> = (0..10_240u32)
    .map(|i| ChunkMeta {
      len: 4_194_304,
      digest: [u8::try_from(i % 251).expect("fits u8"); 16],
    })
    .collect();
  let wire_sig = encode_chunk_list(&sig_li)?;
  assert!(
    wire_sig.len() < 1_048_576,
    "40 GiB chunk signature must fit well below 1 MiB, got {}",
    wire_sig.len()
  );
  assert_eq!(decode_chunk_list(&wire_sig)?, sig_li);

  // 2. StreamingCutter matches reference FastCDC::new across multi-refill windows & max_size caps.
  let dir = TempDir::new("cdc-match")?;
  let rand_path = dir.path().join("rand.bin");
  let rand_data = make_random_payload(5 * 1024 * 1024 + 12_345, 0xFEDC_BA98_7654_3211);
  fs::write(&rand_path, &rand_data)?;
  for avg in [65_536usize, 131_072] {
    let min = avg / 4;
    let max = avg * 4;
    let ref_cuts: Vec<usize> = FastCDC::new(&rand_data, min, avg, max)
      .map(|c| c.length)
      .collect();
    let (root, stream_li) = chunk_file_with_avg(&rand_path, avg)?;
    assert_eq!(
      root,
      PayloadDigest::from(*blake3_hash(&rand_data).as_bytes())
    );
    let got_cuts: Vec<usize> = stream_li.iter().map(|c| c.len as usize).collect();
    assert_eq!(got_cuts, ref_cuts);
  }

  let zero_path = dir.path().join("zeros.bin");
  let zero_data = vec![0u8; 600 * 1024 + 17];
  fs::write(&zero_path, &zero_data)?;
  let ref_zero_cuts: Vec<usize> = FastCDC::new(&zero_data, 16_384, 65_536, 262_144)
    .map(|c| c.length)
    .collect();
  let (zroot, zstream_li) = chunk_file_with_avg(&zero_path, 65_536)?;
  assert_eq!(
    zroot,
    PayloadDigest::from(*blake3_hash(&zero_data).as_bytes())
  );
  assert_eq!(
    zstream_li
      .iter()
      .map(|c| c.len as usize)
      .collect::<Vec<_>>(),
    ref_zero_cuts
  );

  // 3. Striped parallel blake3::hazmat matches blake3::hash bit-for-bit above 16 MiB.
  let big_path = dir.path().join("big_18m.bin");
  let big_data = make_random_payload(18 * 1024 * 1024 + 777, 0xB1A4_E300_1234_9999);
  fs::write(&big_path, &big_data)?;
  let expect_big = PayloadDigest::from(*blake3_hash(&big_data).as_bytes());
  assert_eq!(hash_file_blake3(&big_path)?, expect_big);
  let (stream_big_root, stream_big_chunks) = chunk_file_streaming(&big_path)?;
  assert_eq!(stream_big_root, expect_big);
  assert_eq!(
    chunk_offset_li(&stream_big_chunks)
      .last()
      .copied()
      .unwrap_or(0)
      + u64::from(stream_big_chunks.last().map_or(0, |c| c.len)),
    big_data.len() as u64
  );
  OK
}

#[test]
fn finalize_part_rejects_tampered_local_baseline_preserving_mtime() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("tamper-srv")?;
    let cli_dir = TempDir::new("tamper-cli")?;
    let cli_file = cli_dir.path().join("delta.bin");
    let srv_file = srv_dir.path().join("delta.bin");

    let base = make_random_payload(2 * 1024 * 1024, 0x7A49_E200_0001);
    fs::write(&cli_file, &base)?;

    let push_once = |srv_root: PathBuf, cli_root: PathBuf| async move {
      let mut srv_cfg = SyncConfig::new(srv_root);
      srv_cfg.pin_cpu = false;
      let mut cli_cfg = SyncConfig::new(cli_root);
      cli_cfg.pin_cpu = false;
      let srv_auth = StandaloneSecretAuth::with_node_seed(b"tamper-secret", b"srv-node");
      let cli_auth = StandaloneSecretAuth::with_node_seed(b"tamper-secret", b"cli-node");
      let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
      let peer_addrs = srv_conn.local_addr_li();
      let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });
      let cli_res = run_push(peer_addrs, cli_cfg, cli_auth).await;
      let srv_res = srv_task
        .await
        .map_err(|_| anyhow!("server task panicked"))?;
      Ok::<_, aok::Error>((srv_res, cli_res))
    };

    // 1. Initial push populates server file + chunk_cache.bin.
    let (srv1, cli1) =
      push_once(srv_dir.path().to_path_buf(), cli_dir.path().to_path_buf()).await?;
    assert_eq!(srv1?.root_digest, cli1?.root_digest);

    // 2. Corrupt 32 bytes inside chunk 0 on the server while preserving exact mtime & size.
    let orig_mtime_ns = fs::metadata(&srv_file)?
      .modified()?
      .duration_since(UNIX_EPOCH)?
      .as_nanos();
    let mut corrupted = fs::read(&srv_file)?;
    for byte in &mut corrupted[128..160] {
      *byte ^= 0xFF;
    }
    fs::write(&srv_file, &corrupted)?;
    set_time(
      &srv_file,
      None,
      Some(i64::try_from(orig_mtime_ns).unwrap_or(i64::MAX)),
    )
    .await?;

    // 3. Modify 64 KiB in the middle of client file -> delta push reuses chunk 0 on server
    //    via cached signature, which `finalize_part` must catch via VerifyFileBlake3!
    let mut updated = base;
    for (idx, byte) in updated[1_048_576..1_048_576 + 65_536]
      .iter_mut()
      .enumerate()
    {
      *byte = u8::try_from(idx % 251).expect("fits u8").wrapping_mul(17);
    }
    sleep(Duration::from_millis(20)).await;
    fs::write(&cli_file, &updated)?;

    let (srv2, cli2) =
      push_once(srv_dir.path().to_path_buf(), cli_dir.path().to_path_buf()).await?;
    assert!(
      matches!(srv2, Err(Error::DigestMismatch)),
      "expected server finalize_part to catch tampered baseline, got: {srv2:?}"
    );
    assert!(
      cli2.is_err(),
      "client must fail when server aborts finalize"
    );

    // Staging `.msync.part.*` file must be cleaned up on verification failure.
    let mut leftover_parts = Vec::new();
    for entry in fs::read_dir(srv_dir.path())? {
      let name = entry?.file_name().to_string_lossy().into_owned();
      if name.starts_with(".msync.part.") {
        leftover_parts.push(name);
      }
    }
    assert!(
      leftover_parts.is_empty(),
      "leftover staging files after DigestMismatch: {leftover_parts:?}"
    );

    // 4. Subsequent push auto-recovers because the poisoned cache entry was evicted & saved.
    let (srv3, cli3) =
      push_once(srv_dir.path().to_path_buf(), cli_dir.path().to_path_buf()).await?;
    assert_eq!(srv3?.root_digest, cli3?.root_digest);
    assert_eq!(fs::read(&srv_file)?, updated);
    OK
  })
}

#[cfg(all(unix, feature = "cli"))]
#[test]
fn watch_collect_dir_guards_against_symlink_loop() -> Void {
  use std::os::unix::fs::symlink;

  use msync::runner::collect_watch_dir_li_for_root;

  let root = TempDir::new("watch-loop")?;
  fs::create_dir_all(root.path().join("a/b"))?;
  symlink("../../a", root.path().join("a/b/back"))?;
  symlink(".", root.path().join("self_loop"))?;

  let (dir_li, all_covered) = collect_watch_dir_li_for_root(root.path(), None, true, None, &[]);
  assert!(all_covered, "expected all real directories covered");
  assert_eq!(
    dir_li.len(),
    3,
    "expected only root, a, and a/b without symlink traversal: {dir_li:?}"
  );
  OK
}

#[test]
fn zero_copy_mux_and_mzstd_worker_codec_roundtrip() -> Void {
  let payload = Bytes::from(make_random_payload(128 * 1024, 0x2E20_C097_0001));
  let frame = SyncFrame::DataFrame {
    req_id: 9,
    file_id: 3,
    chunk_index: 2,
    offset: 128,
    raw_len: u32::try_from(payload.len())?,
    chunk_digest: [0x11; 16],
    comp_type: u8::from(Type::Raw),
    payload: payload.clone(),
  };
  let wire = encode_wire_frame(&frame)?;
  let wire_start = wire.as_ptr().addr();
  let wire_end = wire_start + wire.len();

  let mut mux = StreamFrameMux::new();
  let decoded = mux.push_bytes(5, wire.clone())?;
  assert_eq!(decoded.len(), 1);
  match &decoded[0] {
    SyncFrame::DataFrame {
      payload: got_payload,
      ..
    } => {
      assert_eq!(got_payload, &payload);
      let ptr_addr = got_payload.as_ptr().addr();
      assert!(
        ptr_addr >= wire_start && ptr_addr + got_payload.len() <= wire_end,
        "expected DataFrame payload to slice zero-copy out of input wire Bytes"
      );
    }
    other => return Err(anyhow!("unexpected frame: {other:?}")),
  }

  let mid = wire.len() / 2;
  assert!(mux.push_bytes(7, wire.slice(..mid))?.is_empty());
  let reassembled = mux.push_bytes(7, wire.slice(mid..))?;
  assert_eq!(reassembled, vec![frame]);

  // Verify all 3 window-log buckets (<=256K:18, <=1M:20, >1M:21) produced by mzstd
  // stay wire-compatible with autozstd decoders.
  let mut comp = Compressor::new(Some(Level::Fast));
  for size in [64 * 1024usize, 512 * 1024, 2 * 1024 * 1024] {
    let raw = make_compressible_payload(size);
    let (kind, encoded) = comp.encode_owned(raw.clone(), 0);
    assert_eq!(kind, Type::Zstd);
    assert_eq!(
      Compressor::decode_payload(u8::from(kind), Bytes::from(encoded.clone()), size)?.as_ref(),
      raw.as_slice()
    );
    assert_eq!(decode_payload_limit(kind, &encoded, size)?, raw);
    let mut env = Vec::with_capacity(encoded.len() + 1);
    env.push(u8::from(kind));
    env.extend_from_slice(&encoded);
    assert_eq!(autozstd_decode(&env)?, raw);
  }
  OK
}

fn make_tagged_compressible(total: usize, tag: &str) -> Vec<u8> {
  let mut buf = make_compressible_payload(total);
  let prefix = tag.as_bytes();
  let take = prefix.len().min(buf.len());
  buf[..take].copy_from_slice(&prefix[..take]);
  buf
}

#[test]
fn large_file_sliding_window_handles_over_2000_files_without_emfile() -> Void {
  Runtime::new()?.block_on(async {
    const FILE_CNT: usize = 2_050;
    const FILE_LEN: usize = 33_792; // > SMALL_FILE_MAX (32 KiB)

    let src_dir = TempDir::new("emfile-src")?;
    let dst_push_dir = TempDir::new("emfile-push-dst")?;
    let dst_pull_dir = TempDir::new("emfile-pull-dst")?;

    for idx in 0..FILE_CNT {
      let bucket = idx / 100;
      let dir = src_dir.path().join(format!("d_{bucket:02}"));
      if idx % 100 == 0 {
        fs::create_dir_all(&dir)?;
      }
      let data = make_tagged_compressible(FILE_LEN, &format!("large-{idx:04}-"));
      fs::write(dir.join(format!("f_{idx:04}.dat")), &data)?;
    }

    // 1. Push 2,050 large files client -> server without exceeding process FD limits.
    let srv_auth = StandaloneSecretAuth::with_node_seed(b"emfile-secret", b"srv");
    let cli_auth = StandaloneSecretAuth::with_node_seed(b"emfile-secret", b"cli");
    let mut srv_cfg = SyncConfig::new(dst_push_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    srv_cfg.seed_policy = SeedPolicy::Public;
    srv_cfg.io_timeout = Duration::from_secs(60);

    let mut cli_cfg = SyncConfig::new(src_dir.path().to_path_buf());
    cli_cfg.pin_cpu = false;
    cli_cfg.io_timeout = Duration::from_secs(60);

    let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
    let peer_addrs = srv_conn.local_addr_li();
    let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });
    let cli_push = run_push(peer_addrs, cli_cfg, cli_auth).await?;
    let srv_push = srv_task
      .await
      .map_err(|_| anyhow!("server task panicked"))??;

    assert_eq!(srv_push.total_files, FILE_CNT as u64);
    assert_eq!(cli_push.root_digest, srv_push.root_digest);

    // 2. Pull all 2,050 large files server -> fresh client.
    let srv_auth2 = StandaloneSecretAuth::with_node_seed(b"emfile-secret", b"srv2");
    let cli_auth2 = StandaloneSecretAuth::with_node_seed(b"emfile-secret", b"cli2");
    let mut srv_cfg2 = SyncConfig::new(dst_push_dir.path().to_path_buf());
    srv_cfg2.pin_cpu = false;
    srv_cfg2.seed_policy = SeedPolicy::Public;
    srv_cfg2.io_timeout = Duration::from_secs(60);

    let mut cli_cfg2 = SyncConfig::new(dst_pull_dir.path().to_path_buf());
    cli_cfg2.pin_cpu = false;
    cli_cfg2.io_timeout = Duration::from_secs(60);

    let srv_conn2 = bind_listener(loopback_addr(), &srv_cfg2).await?;
    let peer_addrs2 = srv_conn2.local_addr_li();
    let srv_task2 = spawn_local(async move { serve_conn(srv_conn2, srv_cfg2, srv_auth2).await });
    let cli_pull = run_pull(peer_addrs2, cli_cfg2, cli_auth2).await?;
    let srv_pull = srv_task2
      .await
      .map_err(|_| anyhow!("server pull task panicked"))??;

    assert_eq!(cli_pull.total_files, FILE_CNT as u64);
    assert_eq!(cli_pull.root_digest, srv_pull.root_digest);
    assert_eq!(cli_pull.root_digest, cli_push.root_digest);
    for idx in [0usize, 1024, FILE_CNT - 1] {
      let bucket = idx / 100;
      let rel = format!("d_{bucket:02}/f_{idx:04}.dat");
      let expected = make_tagged_compressible(FILE_LEN, &format!("large-{idx:04}-"));
      assert_eq!(fs::read(dst_pull_dir.path().join(&rel))?, expected);
    }
    OK
  })
}

#[test]
fn eager_sent_drop_recovers_via_retry_chunk_need() -> Void {
  Runtime::new()?.block_on(async {
    // Part A: client honors `ChunkNeed { retry: true }` after eager frames are lost.
    let cli_dir = TempDir::new("retry-cli")?;
    let payload = make_random_payload(256 * 1024, 0xE46E_5201_0000_0001);
    let (root, chunk_li) = chunk_bytes(&payload);
    let payload_len = payload.len();
    let chunk_cnt = chunk_li.len();
    fs::write(cli_dir.path().join("eager.bin"), &payload)?;

    let mut srv_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
    let peer_addrs = srv_conn.local_addr_li();

    let srv_task = spawn_local(async move {
      let srv_auth = StandaloneSecretAuth::with_node_seed(b"retry-secret", b"srv");
      srv_conn.wait_established(Duration::from_secs(10)).await?;
      let handle = srv_conn.handle();
      let ctrl_tx = handle.open_stream(StreamClass::Control, true).await?;
      let mut mux = StreamFrameMux::new();

      let srv_nonce = [0x5Au8; 32];
      handle
        .send(
          ctrl_tx,
          encode_wire_frame(&SyncFrame::AuthChallenge {
            version: PROTO_VERSION,
            subspace: srv_auth.local_subspace(),
            nonce: srv_nonce,
          })?,
          false,
        )
        .await?;

      let client_nonce = loop {
        let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
        if let Some(SyncFrame::HandshakeReq { client_nonce, .. }) = mux
          .push_bytes(chunk.stream, chunk.data)?
          .into_iter()
          .find(|f| matches!(f, SyncFrame::HandshakeReq { .. }))
        {
          break client_nonce;
        }
      };

      handle
        .send(
          ctrl_tx,
          encode_wire_frame(&SyncFrame::HandshakeAck {
            accepted: true,
            server_subspace: srv_auth.local_subspace(),
            server_proof: srv_auth.make_hello_proof(&client_nonce)?,
            seed_policy: SeedPolicy::Public,
            reason: String::new(),
          })?,
          false,
        )
        .await?;

      // Consume RBSR and wait until client finishes sending ManifestBatch, eager frames, and Done.
      let mut eager_file_id = 1u32;
      let mut saw_done = false;
      while !saw_done {
        let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
        for frame in mux.push_bytes(chunk.stream, chunk.data)? {
          match frame {
            SyncFrame::RbsrRangeReq { req_id, .. } => {
              handle
                .send(
                  ctrl_tx,
                  encode_wire_frame(&SyncFrame::RbsrRangeResp {
                    req_id,
                    matched: false,
                    subslice_li: Vec::new(),
                  })?,
                  false,
                )
                .await?;
            }
            SyncFrame::DataFrame { file_id, .. } => {
              // Simulate network dropping all eager DataFrames.
              eager_file_id = file_id;
            }
            SyncFrame::Done { .. } => {
              saw_done = true;
            }
            _ => {}
          }
        }
      }

      // Send retry=true recovery request; client must honor and resend every chunk with req_id=88.
      handle
        .send(
          ctrl_tx,
          encode_wire_frame(&SyncFrame::ChunkNeed {
            req_id: 88,
            file_id: eager_file_id,
            expected_root: root,
            stream_class: StreamClass::Highspeed,
            retry: true,
            selection: ChunkSelection::FullFile,
          })?,
          false,
        )
        .await?;

      let mut reassembled = vec![0u8; payload_len];
      let mut recv_cnt = 0usize;
      while recv_cnt < chunk_cnt {
        let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
        for frame in mux.push_bytes(chunk.stream, chunk.data)? {
          if let SyncFrame::DataFrame {
            req_id: 88,
            offset,
            comp_type,
            raw_len,
            payload: df_payload,
            ..
          } = frame
          {
            let raw = Compressor::decode_payload(comp_type, df_payload, raw_len as usize)?;
            let off = usize::try_from(offset)?;
            reassembled[off..off + raw.len()].copy_from_slice(&raw);
            recv_cnt += 1;
          }
        }
      }
      handle
        .send(
          ctrl_tx,
          encode_wire_frame(&SyncFrame::Done {
            epoch: 1,
            root_digest: root,
            logical_byte_cnt: payload_len as u64,
            file_cnt: 1,
          })?,
          false,
        )
        .await?;
      Ok::<Vec<u8>, aok::Error>(reassembled)
    });

    let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
    cli_cfg.pin_cpu = false;
    let cli_auth = StandaloneSecretAuth::with_node_seed(b"retry-secret", b"cli");
    let _cli_stats = run_push(peer_addrs, cli_cfg, cli_auth).await?;
    let got_part_a = srv_task
      .await
      .map_err(|_| anyhow!("raw server panicked"))??;
    assert_eq!(got_part_a, payload);

    // Part B: real `serve_conn` detects stalled download and emits `ChunkNeed { retry: true }`.
    let srv_dir_b = TempDir::new("retry-srv-b")?;
    let mut srv_cfg_b = SyncConfig::new(srv_dir_b.path().to_path_buf());
    srv_cfg_b.pin_cpu = false;
    let srv_auth_b = StandaloneSecretAuth::with_node_seed(b"retry-b-secret", b"srv");
    let srv_conn_b = bind_listener(loopback_addr(), &srv_cfg_b).await?;
    let peer_addrs_b = srv_conn_b.local_addr_li();
    let srv_task_b =
      spawn_local(async move { serve_conn(srv_conn_b, srv_cfg_b, srv_auth_b).await });

    let cli_auth_b = StandaloneSecretAuth::with_node_seed(b"retry-b-secret", b"cli");
    let link_li = HioUdpLink::bind_pool(loopback_addr(), 4)?;
    let key = SessionKey::dev();
    let secure_li = link_li
      .into_iter()
      .map(|link| key.wrap_udp(link, true))
      .collect();
    let conn = HioMpConn::connect(secure_li, peer_addrs_b, MpConfig::default())?;
    conn.wait_established(Duration::from_secs(10)).await?;
    let handle = conn.handle();
    let ctrl_tx = handle.open_stream(StreamClass::Control, true).await?;
    let high_tx = handle.open_stream(StreamClass::Highspeed, false).await?;
    let mut mux = StreamFrameMux::new();

    let challenge_nonce = loop {
      let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
      if let Some(SyncFrame::AuthChallenge { nonce, .. }) = mux
        .push_bytes(chunk.stream, chunk.data)?
        .into_iter()
        .find(|f| matches!(f, SyncFrame::AuthChallenge { .. }))
      {
        break nonce;
      }
    };
    let mut client_nonce = [0u8; 32];
    getrandom::fill(&mut client_nonce)?;
    handle
      .send(
        ctrl_tx,
        encode_wire_frame(&SyncFrame::HandshakeReq {
          version: PROTO_VERSION,
          subspace: cli_auth_b.local_subspace(),
          client_nonce,
          proof: cli_auth_b.make_hello_proof(&challenge_nonce)?,
          scope_prefix: WillowPath::root(),
          mode: SyncMode::Push,
          conflict_policy: ConflictPolicy::Newest,
        })?,
        false,
      )
      .await?;
    loop {
      let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
      if mux
        .push_bytes(chunk.stream, chunk.data)?
        .into_iter()
        .any(|f| matches!(f, SyncFrame::HandshakeAck { accepted: true, .. }))
      {
        break;
      }
    }

    let entry = Entry::new(
      cli_auth_b.local_subspace(),
      WillowPath::parse("retry.bin")?,
      Timestamp::new(1_700_000_000_000_000_000),
      payload.len() as u64,
      root,
    );
    let meta = SyncEntryMeta {
      file_id: 1,
      chunk_avg_len: u32::try_from(adaptive_chunk_spec(payload.len() as u64).1).unwrap_or(65_536),
      lengthy: LengthyEntry::new(entry, payload.len() as u64),
      tombstone: false,
    };
    handle
      .send(
        ctrl_tx,
        encode_wire_frame(&SyncFrame::ManifestBatch {
          batch_id: 1,
          is_last: true,
          comp_type: 0,
          payload: Bytes::from(encode_manifest_list(&[meta])?),
        })?,
        false,
      )
      .await?;
    handle
      .send(
        ctrl_tx,
        encode_wire_frame(&SyncFrame::Done {
          epoch: 1,
          root_digest: root,
          logical_byte_cnt: payload.len() as u64,
          file_cnt: 1,
        })?,
        false,
      )
      .await?;

    let mut initial_req_id = None;
    let deadline = Instant::now() + Duration::from_secs(4);
    let sig_req_id = loop {
      assert!(
        Instant::now() < deadline,
        "server did not emit GetSig for a stalled full stream within timeout"
      );
      let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
      let mut found = None;
      for frame in mux.push_bytes(chunk.stream, chunk.data)? {
        match frame {
          SyncFrame::ChunkNeed {
            req_id,
            retry,
            file_id: 1,
            selection: ChunkSelection::FullFile,
            ..
          } => {
            assert!(!retry, "full stream retry must switch to GetSig");
            // Ignore initial request so the download stalls.
            initial_req_id = Some(req_id);
          }
          SyncFrame::GetSig {
            req_id, file_id: 1, ..
          } => {
            assert!(
              initial_req_id.is_some(),
              "GetSig must follow the stalled stream"
            );
            found = Some(req_id);
            break;
          }
          _ => {}
        }
      }
      if let Some(rid) = found {
        break rid;
      }
    };
    assert_ne!(Some(sig_req_id), initial_req_id);

    let chunk_avg_len =
      u32::try_from(adaptive_chunk_spec(payload.len() as u64).1).unwrap_or(65_536);
    handle
      .send(
        ctrl_tx,
        encode_wire_frame(&SyncFrame::ChunkSig {
          req_id: sig_req_id,
          file_id: 1,
          root_digest: root,
          chunk_avg_len,
          comp_type: 0,
          payload: Bytes::from(encode_chunk_list(&chunk_li)?),
        })?,
        false,
      )
      .await?;
    let retry_req_id = loop {
      let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
      let mut found = None;
      for frame in mux.push_bytes(chunk.stream, chunk.data)? {
        if let SyncFrame::ChunkNeed {
          req_id, file_id: 1, ..
        } = frame
        {
          found = Some(req_id);
          break;
        }
      }
      if let Some(rid) = found {
        break rid;
      }
    };

    let offset_li = chunk_offset_li(&chunk_li);
    for (idx, meta) in chunk_li.iter().enumerate() {
      let off = offset_li[idx];
      let slice = &payload[off as usize..off as usize + meta.len as usize];
      handle
        .send(
          high_tx,
          encode_wire_frame(&SyncFrame::DataFrame {
            req_id: retry_req_id,
            file_id: 1,
            chunk_index: u32::try_from(idx)?,
            offset: off,
            raw_len: meta.len,
            chunk_digest: meta.digest,
            comp_type: 0,
            payload: Bytes::copy_from_slice(slice),
          })?,
          false,
        )
        .await?;
    }

    loop {
      let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
      if mux
        .push_bytes(chunk.stream, chunk.data)?
        .into_iter()
        .any(|f| matches!(f, SyncFrame::Done { .. }))
      {
        break;
      }
    }
    let _ = handle.close().await;
    let _srv_stats_b = srv_task_b
      .await
      .map_err(|_| anyhow!("server B panicked"))??;
    assert_eq!(fs::read(srv_dir_b.path().join("retry.bin"))?, payload);
    OK
  })
}

#[test]
fn bidi_full_duplex_and_pack_need_batched_small_files() -> Void {
  Runtime::new()?.block_on(async {
    const SMALL_PER_SIDE: usize = 600; // > PACK_NEED_BATCH_MAX (512)
    const LARGE_PER_SIDE: usize = 24; // > MAX_ACTIVE_LARGE_FILES (16)
    const LARGE_LEN: usize = 64 * 1024;

    let srv_dir = TempDir::new("bidi-srv")?;
    let cli_dir = TempDir::new("bidi-cli")?;
    fs::create_dir_all(srv_dir.path().join("s"))?;
    fs::create_dir_all(srv_dir.path().join("l"))?;
    fs::create_dir_all(cli_dir.path().join("s"))?;
    fs::create_dir_all(cli_dir.path().join("l"))?;

    for idx in 0..SMALL_PER_SIDE {
      let srv_small = make_tagged_compressible(1024, &format!("srv-s-{idx:04}-"));
      fs::write(
        srv_dir.path().join(format!("s/srv_{idx:04}.txt")),
        &srv_small,
      )?;
      let cli_small = make_tagged_compressible(1024, &format!("cli-s-{idx:04}-"));
      fs::write(
        cli_dir.path().join(format!("s/cli_{idx:04}.txt")),
        &cli_small,
      )?;
    }
    for idx in 0..LARGE_PER_SIDE {
      let srv_large = make_tagged_compressible(LARGE_LEN, &format!("srv-l-{idx:02}-"));
      fs::write(
        srv_dir.path().join(format!("l/srv_{idx:02}.bin")),
        &srv_large,
      )?;
      let cli_large = make_tagged_compressible(LARGE_LEN, &format!("cli-l-{idx:02}-"));
      fs::write(
        cli_dir.path().join(format!("l/cli_{idx:02}.bin")),
        &cli_large,
      )?;
    }

    let srv_conflict_path = srv_dir.path().join("conflict.txt");
    let cli_conflict_path = cli_dir.path().join("conflict.txt");
    fs::write(&srv_conflict_path, b"server-older-conflict")?;
    fs::write(&cli_conflict_path, b"client-newer-conflict")?;
    set_time(&srv_conflict_path, None, Some(1_000_000_000_000)).await?;
    set_time(&cli_conflict_path, None, Some(2_000_000_000_000)).await?;

    let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    srv_cfg.seed_policy = SeedPolicy::Public;
    srv_cfg.conflict_policy = ConflictPolicy::KeepBoth;

    let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
    cli_cfg.pin_cpu = false;
    cli_cfg.conflict_policy = ConflictPolicy::KeepBoth;

    let (srv_stats, cli_stats) = run_pair(srv_cfg, cli_cfg, false).await?;
    let expected_files = (SMALL_PER_SIDE * 2 + LARGE_PER_SIDE * 2 + 2) as u64;
    assert_eq!(cli_stats.conflict_cnt, 1);
    assert_eq!(cli_stats.total_files, expected_files);
    assert_eq!(srv_stats.total_files, expected_files);
    assert_eq!(cli_stats.root_digest, srv_stats.root_digest);

    assert_eq!(
      fs::read(cli_dir.path().join("s/srv_0599.txt"))?,
      make_tagged_compressible(1024, "srv-s-0599-")
    );
    assert_eq!(
      fs::read(srv_dir.path().join("s/cli_0599.txt"))?,
      make_tagged_compressible(1024, "cli-s-0599-")
    );
    assert_eq!(
      fs::read(cli_dir.path().join("l/srv_23.bin"))?,
      make_tagged_compressible(LARGE_LEN, "srv-l-23-")
    );
    assert_eq!(
      fs::read(srv_dir.path().join("l/cli_23.bin"))?,
      make_tagged_compressible(LARGE_LEN, "cli-l-23-")
    );
    assert_eq!(fs::read(&srv_conflict_path)?, b"client-newer-conflict");
    assert_eq!(fs::read(&cli_conflict_path)?, b"client-newer-conflict");
    OK
  })
}

#[test]
fn secret_material_is_redacted_from_debug() {
  let auth = StandaloneSecretAuth::with_node_seed(b"debug-secret", b"debug-node");
  let text = format!("{auth:?}");
  assert!(text.contains("[REDACTED]"), "auth debug: {text}");
  assert!(!text.contains("debug-secret"));
  let key = SessionKey::dev();
  assert_eq!(format!("{key:?}"), "SessionKey([REDACTED])");
}

fn root_slice() -> AreaSlice {
  AreaSlice {
    subspace: None,
    path_prefix: WillowPath::root(),
    range: ReconciliationRange {
      start: ReconciliationIndex {
        timestamp: Timestamp::ZERO,
        path: WillowPath::root(),
        subspace: SubspaceId::MIN,
      },
      end: None,
    },
  }
}

fn has_part_file(dir: &Path) -> aok::Result<bool> {
  for entry in fs::read_dir(dir)? {
    let name = entry?.file_name();
    if name
      .to_str()
      .is_some_and(|name| name.starts_with(".msync.part."))
    {
      return Ok(true);
    }
  }
  Ok(false)
}

#[test]
fn pack_need_for_grown_entry_returns_explicit_error() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("packneed-stale")?;
    // Larger than SMALL_FILE_MAX (32 KiB): a stale small-file plan must not
    // leave the peer waiting for a PackBatch that will never arrive.
    let payload = make_random_payload(96 * 1024, 0x9A11_0BEE_0000_0001);
    let root = payload_root(&payload);
    fs::write(srv_dir.path().join("big.bin"), &payload)?;

    let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    srv_cfg.seed_policy = SeedPolicy::Public;
    srv_cfg.io_timeout = Duration::from_secs(5);
    let srv_auth = StandaloneSecretAuth::with_node_seed(b"packneed-secret", b"srv");
    let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
    let peer_addrs = srv_conn.local_addr_li();
    let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });

    let cli_auth = StandaloneSecretAuth::with_node_seed(b"packneed-secret", b"cli");
    let link_li = HioUdpLink::bind_pool(loopback_addr(), 4)?;
    let key = SessionKey::dev();
    let secure_li = link_li
      .into_iter()
      .map(|link| key.wrap_udp(link, true))
      .collect();
    let conn = HioMpConn::connect(secure_li, peer_addrs, MpConfig::default())?;
    conn.wait_established(Duration::from_secs(10)).await?;
    let handle = conn.handle();
    let ctrl_tx = handle.open_stream(StreamClass::Control, true).await?;
    let mut mux = StreamFrameMux::new();

    let challenge_nonce = loop {
      let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
      if let Some(SyncFrame::AuthChallenge { nonce, .. }) = mux
        .push_bytes(chunk.stream, chunk.data)?
        .into_iter()
        .find(|f| matches!(f, SyncFrame::AuthChallenge { .. }))
      {
        break nonce;
      }
    };
    let mut client_nonce = [0u8; 32];
    getrandom::fill(&mut client_nonce)?;
    handle
      .send(
        ctrl_tx,
        encode_wire_frame(&SyncFrame::HandshakeReq {
          version: PROTO_VERSION,
          subspace: cli_auth.local_subspace(),
          client_nonce,
          proof: cli_auth.make_hello_proof(&challenge_nonce)?,
          scope_prefix: WillowPath::root(),
          mode: SyncMode::Pull,
          conflict_policy: ConflictPolicy::Newest,
        })?,
        false,
      )
      .await?;
    loop {
      let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
      if mux
        .push_bytes(chunk.stream, chunk.data)?
        .into_iter()
        .any(|f| matches!(f, SyncFrame::HandshakeAck { accepted: true, .. }))
      {
        break;
      }
    }

    // Force a manifest so the server allocates local file_id 1 for big.bin.
    handle
      .send(
        ctrl_tx,
        encode_wire_frame(&SyncFrame::RbsrRangeReq {
          req_id: 1,
          slice: root_slice(),
          summary: Summary::neutral(),
        })?,
        false,
      )
      .await?;
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
      assert!(Instant::now() < deadline, "no RBSR response");
      let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
      if mux
        .push_bytes(chunk.stream, chunk.data)?
        .into_iter()
        .any(|f| matches!(f, SyncFrame::RbsrRangeResp { .. }))
      {
        break;
      }
    }

    // An explicitly empty IndexList must not degrade into a whole-file resend.
    handle
      .send(
        ctrl_tx,
        encode_wire_frame(&SyncFrame::ChunkNeed {
          req_id: 2,
          file_id: 1,
          expected_root: root,
          stream_class: StreamClass::Highspeed,
          retry: false,
          selection: ChunkSelection::IndexList(Vec::new()),
        })?,
        false,
      )
      .await?;
    let quiet_deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < quiet_deadline {
      match timeout(Duration::from_millis(100), handle.recv()).await {
        Ok(Some(chunk)) => {
          for frame in mux.push_bytes(chunk.stream, chunk.data)? {
            assert!(
              !matches!(frame, SyncFrame::DataFrame { file_id: 1, .. }),
              "empty IndexList must not retransmit the whole file"
            );
          }
        }
        Ok(None) => break,
        Err(_) => {}
      }
    }

    handle
      .send(
        ctrl_tx,
        encode_wire_frame(&SyncFrame::PackNeed {
          req_id: 3,
          stream_class: StreamClass::Highspeed,
          item_li: vec![(1, root)],
        })?,
        false,
      )
      .await?;
    let deadline = Instant::now() + Duration::from_secs(4);
    let code = loop {
      assert!(
        Instant::now() < deadline,
        "stale PackNeed was silently skipped"
      );
      let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
      let mut found = None;
      for frame in mux.push_bytes(chunk.stream, chunk.data)? {
        match frame {
          SyncFrame::ErrorMsg { code, message } => {
            assert!(message.contains("no longer small"), "message: {message}");
            found = Some(code);
            break;
          }
          SyncFrame::DataFrame { file_id: 1, .. } => {
            panic!("stale PackNeed must not fall back to a data stream");
          }
          _ => {}
        }
      }
      if let Some(code) = found {
        break code;
      }
    };
    assert_eq!(code, 409);
    let _ = handle.close().await;
    let _ = srv_task.await;
    OK
  })
}

#[test]
fn client_retries_stalled_pull_and_cleans_part() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("cli-retry-srv")?;
    let cli_dir = TempDir::new("cli-retry-cli")?;
    let payload = make_random_payload(160 * 1024, 0xC11E_4700_0000_0001);
    let (root, chunk_li) = chunk_bytes(&payload);
    let chunk_avg_len =
      u32::try_from(adaptive_chunk_spec(payload.len() as u64).1).unwrap_or(65_536);

    let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
    let peer_addrs = srv_conn.local_addr_li();

    let srv_task = spawn_local(async move {
      let srv_auth = StandaloneSecretAuth::with_node_seed(b"cli-retry-secret", b"srv");
      srv_conn.wait_established(Duration::from_secs(10)).await?;
      let handle = srv_conn.handle();
      let ctrl_tx = handle.open_stream(StreamClass::Control, true).await?;
      let mut mux = StreamFrameMux::new();

      let srv_nonce = [0x77u8; 32];
      handle
        .send(
          ctrl_tx,
          encode_wire_frame(&SyncFrame::AuthChallenge {
            version: PROTO_VERSION,
            subspace: srv_auth.local_subspace(),
            nonce: srv_nonce,
          })?,
          false,
        )
        .await?;
      let client_nonce = loop {
        let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
        let mut found = None;
        for frame in mux.push_bytes(chunk.stream, chunk.data)? {
          if let SyncFrame::HandshakeReq { client_nonce, .. } = frame {
            found = Some(client_nonce);
            break;
          }
        }
        if let Some(client_nonce) = found {
          break client_nonce;
        }
      };
      handle
        .send(
          ctrl_tx,
          encode_wire_frame(&SyncFrame::HandshakeAck {
            accepted: true,
            server_subspace: srv_auth.local_subspace(),
            server_proof: srv_auth.make_hello_proof(&client_nonce)?,
            seed_policy: SeedPolicy::Public,
            reason: String::new(),
          })?,
          false,
        )
        .await?;

      let entry = Entry::new(
        srv_auth.local_subspace(),
        WillowPath::parse("retry-client.bin")?,
        Timestamp::new(1_700_000_000_000_000_000),
        payload.len() as u64,
        root,
      );
      let meta = SyncEntryMeta {
        file_id: 1,
        chunk_avg_len,
        lengthy: LengthyEntry::new(entry, payload.len() as u64),
        tombstone: false,
      };
      let manifest_payload = Bytes::from(encode_manifest_list(&[meta])?);

      let mut saw_initial_need = false;
      loop {
        let chunk = handle.recv().await.ok_or_else(|| anyhow!("eof"))?;
        let mut retried = false;
        for frame in mux.push_bytes(chunk.stream, chunk.data)? {
          match frame {
            SyncFrame::RbsrRangeReq { req_id, .. } => {
              handle
                .send(
                  ctrl_tx,
                  encode_wire_frame(&SyncFrame::ManifestBatch {
                    batch_id: 1,
                    is_last: true,
                    comp_type: 0,
                    payload: manifest_payload.clone(),
                  })?,
                  false,
                )
                .await?;
              handle
                .send(
                  ctrl_tx,
                  encode_wire_frame(&SyncFrame::RbsrRangeResp {
                    req_id,
                    matched: false,
                    subslice_li: Vec::new(),
                  })?,
                  false,
                )
                .await?;
            }
            SyncFrame::GetSig {
              req_id, file_id, ..
            } => {
              handle
                .send(
                  ctrl_tx,
                  encode_wire_frame(&SyncFrame::ChunkSig {
                    req_id,
                    file_id,
                    root_digest: root,
                    chunk_avg_len,
                    comp_type: 0,
                    payload: Bytes::from(encode_chunk_list(&chunk_li)?),
                  })?,
                  false,
                )
                .await?;
            }
            SyncFrame::ChunkNeed { retry, .. } => {
              if retry {
                retried = true;
                break;
              }
              saw_initial_need = true;
            }
            _ => {}
          }
        }
        if retried {
          assert!(saw_initial_need, "retry must follow an unfilled request");
          break;
        }
      }
      let _ = handle.close().await;
      Ok::<(), aok::Error>(())
    });

    let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
    cli_cfg.pin_cpu = false;
    cli_cfg.io_timeout = Duration::from_secs(3);
    cli_cfg.stall_timeout = Duration::ZERO;
    let cli_auth = StandaloneSecretAuth::with_node_seed(b"cli-retry-secret", b"cli");
    let cli_task = spawn_local(async move { run_pull(peer_addrs, cli_cfg, cli_auth).await });

    srv_task
      .await
      .map_err(|_| anyhow!("raw server panicked"))??;
    let cli_res = cli_task.await.map_err(|_| anyhow!("client panicked"))?;
    assert!(cli_res.is_err(), "aborted pull must surface an error");
    assert!(
      !has_part_file(cli_dir.path())?,
      "abandoned ActiveFileDownload must drop its .msync.part staging file"
    );
    OK
  })
}

#[test]
fn no_gitignore_skips_nested_gitignore_during_parallel_split() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("no-gi-srv")?;
    let cli_dir = TempDir::new("no-gi-cli")?;
    for sub in ["a", "b", "c", "d"] {
      let dir = cli_dir.path().join(sub);
      fs::create_dir_all(&dir)?;
      fs::write(dir.join(".gitignore"), "*.log\n")?;
      fs::write(dir.join("keep.log"), format!("log-{sub}"))?;
    }

    let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    srv_cfg.respect_gitignore = false;
    let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
    cli_cfg.pin_cpu = false;
    cli_cfg.respect_gitignore = false;
    cli_cfg.worker_cnt = 4;
    let srv_auth = StandaloneSecretAuth::with_node_seed(b"no-gi-secret", b"srv");
    let cli_auth = StandaloneSecretAuth::with_node_seed(b"no-gi-secret", b"cli");

    let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
    let peer_addrs = srv_conn.local_addr_li();
    let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });
    let cli_stat = run_push(peer_addrs, cli_cfg, cli_auth).await?;
    let _srv_stat = srv_task
      .await
      .map_err(|_| anyhow!("server task panicked"))??;

    assert_eq!(cli_stat.total_files, 8);
    for sub in ["a", "b", "c", "d"] {
      assert_eq!(
        fs::read_to_string(srv_dir.path().join(sub).join("keep.log"))?,
        format!("log-{sub}")
      );
    }
    OK
  })
}

#[cfg(unix)]
#[test]
fn delta_push_onto_readonly_baseline_succeeds() -> Void {
  use std::os::unix::fs::PermissionsExt;

  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("ro-base-srv")?;
    let cli_dir = TempDir::new("ro-base-cli")?;
    let base = make_random_payload(512 * 1024, 0xA913_0001);
    let srv_file = srv_dir.path().join("big.bin");
    let cli_file = cli_dir.path().join("big.bin");
    fs::write(&srv_file, &base)?;
    fs::set_permissions(&srv_file, fs::Permissions::from_mode(0o444))?;

    let mut updated = base;
    for byte in &mut updated[256 * 1024..256 * 1024 + 32 * 1024] {
      *byte ^= 0x5A;
    }
    fs::write(&cli_file, &updated)?;

    let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
    cli_cfg.pin_cpu = false;
    let srv_auth = StandaloneSecretAuth::with_node_seed(b"ro-base-secret", b"srv");
    let cli_auth = StandaloneSecretAuth::with_node_seed(b"ro-base-secret", b"cli");

    let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
    let peer_addrs = srv_conn.local_addr_li();
    let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });
    let cli_stat = run_push(peer_addrs, cli_cfg, cli_auth).await?;
    let srv_stat = srv_task
      .await
      .map_err(|_| anyhow!("server task panicked"))??;

    assert_eq!(cli_stat.root_digest, srv_stat.root_digest);
    assert_eq!(fs::read(&srv_file)?, updated);
    let _ = fs::set_permissions(&srv_file, fs::Permissions::from_mode(0o644));
    OK
  })
}

#[cfg(unix)]
#[test]
fn subdir_symlink_escape_rejected_during_sync() -> Void {
  use std::os::unix::fs::symlink;

  Runtime::new()?.block_on(async {
    let outside = TempDir::new("sub-sym-outside")?;
    let srv_dir = TempDir::new("sub-sym-srv")?;
    let cli_dir = TempDir::new("sub-sym-cli")?;
    fs::write(outside.path().join("secret.txt"), b"outside-secret")?;
    symlink(outside.path(), cli_dir.path().join("esc"))?;

    let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
    cli_cfg.pin_cpu = false;
    cli_cfg.subdir = Some(WillowPath::parse("esc")?);

    let srv_auth = StandaloneSecretAuth::with_node_seed(b"sub-sym-secret", b"srv");
    let cli_auth = StandaloneSecretAuth::with_node_seed(b"sub-sym-secret", b"cli");

    let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
    let peer_addrs = srv_conn.local_addr_li();
    let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });
    let cli_res = run_push(peer_addrs, cli_cfg, cli_auth).await;
    drop(srv_task);

    assert!(
      matches!(cli_res, Err(Error::PathEscape)),
      "expected Error::PathEscape for symlinked --subdir, got {cli_res:?}"
    );
    assert!(
      !srv_dir.path().join("esc").exists(),
      "symlinked --subdir target must not be written to server"
    );
    OK
  })
}

#[cfg(unix)]
#[test]
fn catalog_retain_fresh_drops_symlink_replacement() -> Void {
  use std::os::unix::fs::symlink;

  let root = TempDir::new("cat-sym-root")?;
  let outside = TempDir::new("cat-sym-out")?;
  let payload = b"same-size-bytes";
  let real_path = root.path().join("doc.txt");
  let out_path = outside.path().join("secret.txt");
  fs::write(&real_path, payload)?;
  fs::write(&out_path, payload)?;

  let meta = fs::symlink_metadata(&out_path)?;
  let mtime_ns = meta
    .modified()?
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
  let mut catalog = SyncCatalog::new();
  catalog.put(CatalogEntry::live(
    Entry::new(
      SubspaceId::from_bytes([1; 32]),
      WillowPath::parse("doc.txt")?,
      Timestamp::new(mtime_ns),
      u64::try_from(payload.len())?,
      payload_root(payload),
    ),
    u64::try_from(payload.len())?,
    empty_chunk_li(),
  ));

  fs::remove_file(&real_path)?;
  symlink(&out_path, &real_path)?;
  assert_eq!(catalog.retain_fresh(root.path()), 1);
  assert!(catalog.is_empty());
  OK
}
