use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::{Path, PathBuf},
  sync::Arc,
  time::Duration,
};

use aok::{OK, Void, anyhow};
use autozstd::{Choice, Level, Type};
use bytes::Bytes;
use mpath_core::{MpConfig, StreamClass};
use mpath_qio::{QioMpConn, QioUdpLink};
use msync::{
  Compressor, ComputeOutput, ComputePool, ComputeTask, ConflictPolicy, Entry, Error, LengthyEntry,
  PROTO_VERSION, Path as WillowPath, SeedPolicy, StandaloneSecretAuth, StreamFrameMux, SyncAuth,
  SyncConfig, SyncEntryMeta, SyncFrame, SyncMode, SyncStats, Timestamp, bind_listener,
  build_delta_plan, chunk_bytes, empty_chunk_li, encode_manifest_list, encode_wire_frame,
  payload_root, run_bidi_sync, run_pull, run_push, serve_conn,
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
    let data_a = make_compressible_payload(128 * 1024);
    let (_, chunk_li) = chunk_bytes(&data_a);
    let plan_expect = build_delta_plan(&chunk_li, &[]);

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
      .submit(ComputeTask::BuildDelta {
        job_id: j2,
        rel_path: "a.bin".to_owned(),
        remote_chunk_li: Arc::from(chunk_li),
        local_chunk_li: empty_chunk_li(),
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
    match out2 {
      ComputeOutput::BuildDelta { plan, .. } => {
        assert_eq!(plan.missing_index_li, plan_expect.missing_index_li);
      }
      _ => return Err(Error::Protocol.into()),
    }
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
    let link_li = QioUdpLink::bind_pool(loopback_addr(), 4)?;
    let conn = QioMpConn::connect(link_li, peer_addrs, MpConfig::default())?;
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

    let path = WillowPath::parse("ooo.bin")?;
    let entry = Entry::new(
      cli_auth.local_subspace(),
      path.clone(),
      Timestamp::new(1_700_000_000_000_000_000),
      payload.len() as u64,
      root,
    );
    let meta = SyncEntryMeta {
      lengthy: LengthyEntry::new(entry, payload.len() as u64),
      tombstone: false,
      chunk_li: Arc::from(chunk_li.clone()),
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
      let slice = &payload[meta.offset as usize..meta.offset as usize + meta.len as usize];
      handle
        .send(
          high_tx,
          encode_wire_frame(&SyncFrame::DataFrame {
            req_id,
            path: path.clone(),
            chunk_index: u32::try_from(idx).unwrap_or(0),
            offset: meta.offset,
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
  use msync::{is_reserved_name, rel_to_fs_path};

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

  use mpath_cc::CongestionMode;
  use mpath_ctl::{ControlChannel, ControlMsg, Error as CtlError, PeerEndpoint};
  use msync::{
    SyncSetupReq, bootstrap_client_over_ctl, bootstrap_server_over_ctl, resolve_server_root,
  };
  use qio::chan::{AsyncRx, MAsyncTx, mpsc};

  struct MemCtl {
    ep: PeerEndpoint,
    tx: MAsyncTx<mpsc::Ring<ControlMsg>>,
    rx: AsyncRx<mpsc::Ring<ControlMsg>>,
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
      self.rx.recv().await.map_err(|_| CtlError::Closed)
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
      rx: s2c_rx,
    };
    let srv_ctl = MemCtl {
      ep: PeerEndpoint::ssh(b"cli"),
      tx: s2c_tx,
      rx: c2s_rx,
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
