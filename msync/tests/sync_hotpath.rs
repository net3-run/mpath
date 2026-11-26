use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  num::NonZeroU8,
  path::{Path, PathBuf},
  ptr,
  slice::from_ref,
  thread,
  time::Duration,
};

use aok::{OK, Void, anyhow};
use autozstd::{Choice, Error as AzError, Type, decode};
use bytes::Bytes;
use getrandom::fill as rand_fill;
use log_init::init as init_log;
use msync::{
  AreaSlice, CatalogEntry, Compressor, Entry, Error, PackBatch, Path as WillowPath, PayloadDigest,
  ReconciliationIndex, ReconciliationRange, StandaloneSecretAuth, StreamFrameMux, SubspaceId,
  Summary, SyncCatalog, SyncConfig, SyncFrame, SyncStats, Timestamp, bind_listener, chunk_bytes,
  chunk_digest, chunk_file_streaming, empty_chunk_li, encode_wire_frame, run_push, serve_conn,
};
use qio::{Runtime, spawn_local};

#[ctor::ctor(unsafe)]
fn _log_init() {
  init_log();
}

struct TempDir(PathBuf);

impl TempDir {
  fn new(label: &str) -> aok::Result<Self> {
    let mut rnd = [0u8; 8];
    rand_fill(&mut rnd)?;
    let n = u64::from_le_bytes(rnd);
    let path = temp_dir().join(format!("msync-hotpath-{label}-{n:016x}"));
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
  let unit = b"pub fn msync_hotpath_compressible_unit() -> u64 { 0x1234_5678_9abc_def0 }\n";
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

fn done_frame(epoch: u64) -> SyncFrame {
  SyncFrame::Done {
    epoch,
    root_digest: PayloadDigest::ZERO,
    logical_byte_cnt: 0,
    file_cnt: 0,
  }
}

fn data_frame(req_id: u32, chunk_index: u32, payload: &[u8]) -> SyncFrame {
  SyncFrame::DataFrame {
    req_id,
    path: WillowPath::parse("burst.bin").expect("valid path"),
    chunk_index,
    offset: u64::from(chunk_index) * u64::try_from(payload.len()).expect("payload fits u64"),
    raw_len: u32::try_from(payload.len()).expect("payload fits u32"),
    chunk_digest: chunk_digest(payload),
    comp_type: u8::from(Type::Raw),
    payload: Bytes::copy_from_slice(payload),
  }
}

async fn run_push_pair(srv_dir: &Path, cli_dir: &Path) -> aok::Result<(SyncStats, SyncStats)> {
  let mut srv_cfg = SyncConfig::new(srv_dir.to_path_buf());
  srv_cfg.pin_cpu = false;
  let mut cli_cfg = SyncConfig::new(cli_dir.to_path_buf());
  cli_cfg.pin_cpu = false;

  let srv_auth = StandaloneSecretAuth::with_node_seed(b"hotpath-secret", b"srv-node");
  let cli_auth = StandaloneSecretAuth::with_node_seed(b"hotpath-secret", b"cli-node");
  let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
  let peer_addr_li = srv_conn.local_addr_li();
  let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });
  let cli_stats = run_push(peer_addr_li, cli_cfg, cli_auth).await?;
  let srv_stats = srv_task
    .await
    .map_err(|_| anyhow!("server task panicked"))??;
  Ok((srv_stats, cli_stats))
}

#[test]
fn stream_frame_mux_fast_path_split_and_shrink() -> Void {
  // 1. Several complete frames concatenated into one slice decode directly.
  let direct_frame_li = [done_frame(1), done_frame(2), done_frame(3)];
  let mut wire = Vec::new();
  for frame in &direct_frame_li {
    wire.extend_from_slice(&encode_wire_frame(frame)?);
  }
  let mut mux = StreamFrameMux::new();
  assert_eq!(mux.push(1, &wire)?.as_slice(), direct_frame_li.as_slice());

  // 2. A 256 KiB DataFrame survives one-byte fragmentation on stream 1.
  let payload = make_random_payload(256 * 1024, 0x51A7_0001);
  let big = data_frame(101, 0, &payload);
  let big_wire = encode_wire_frame(&big)?;
  let mut mux = StreamFrameMux::new();
  let mut got = Vec::new();
  let wire_slice: &[u8] = &big_wire;
  for byte in wire_slice {
    got.extend(mux.push(1, from_ref(byte))?);
  }
  assert_eq!(got.as_slice(), from_ref(&big));

  // 3. Varied interleaved splits on streams 1, 3, and 7 reassemble identically.
  let stream_li = [1u32, 3, 7];
  let frame_li: Vec<SyncFrame> = stream_li
    .iter()
    .map(|stream| {
      let data = make_random_payload(256 * 1024, 0x00C0_FFEE_0000 + u64::from(*stream));
      data_frame(200 + *stream, 0, &data)
    })
    .collect();
  let mut wire_li = Vec::with_capacity(frame_li.len());
  for frame in &frame_li {
    wire_li.push(encode_wire_frame(frame)?);
  }
  let step_li = [1usize, 2, 3, 5, 8, 13, 21, 34, 55, 89, 4_096, 65_536];
  let mut mux = StreamFrameMux::new();
  let mut off_li = [0usize; 3];
  let mut got_li: [Vec<SyncFrame>; 3] = [Vec::new(), Vec::new(), Vec::new()];
  let mut step_idx = 0usize;
  loop {
    let mut progressed = false;
    for (slot, stream) in stream_li.iter().enumerate() {
      let wire = &wire_li[slot];
      if off_li[slot] >= wire.len() {
        continue;
      }
      progressed = true;
      let take = step_li[step_idx % step_li.len()].min(wire.len() - off_li[slot]);
      step_idx += 1;
      let end = off_li[slot] + take;
      got_li[slot].extend(mux.push(*stream, &wire[off_li[slot]..end])?);
      off_li[slot] = end;
    }
    if !progressed {
      break;
    }
  }
  for (got, frame) in got_li.iter().zip(&frame_li) {
    assert_eq!(got.as_slice(), from_ref(frame));
  }

  // 4. More than 16 MiB of buffered incomplete bytes is a protocol violation.
  let mut mux = StreamFrameMux::new();
  let body_len = 24 * 1024 * 1024u32;
  let mut head = Vec::with_capacity(5);
  head.extend_from_slice(&body_len.to_be_bytes());
  head.push(0);
  assert!(mux.push(2, &head)?.is_empty());
  let prelude: Bytes = vec![0u8; 8 * 1024 * 1024].into();
  assert!(mux.push(2, &prelude)?.is_empty());
  let overflow: Bytes = vec![0u8; 9 * 1024 * 1024].into();
  let res = mux.push(2, &overflow);
  assert!(matches!(res, Err(Error::Protocol)));

  // 5. A drained 256 KiB burst on stream 3 leaves the mux ready for later frames.
  let burst_payload = make_random_payload(256 * 1024, 0x00C0_FFEE_0303);
  let burst = data_frame(303, 0, &burst_payload);
  let burst_wire = encode_wire_frame(&burst)?;
  let mut mux = StreamFrameMux::new();
  let mut got = Vec::new();
  for chunk in burst_wire.chunks(64 * 1024) {
    got.extend(mux.push(3, chunk)?);
  }
  assert_eq!(got.as_slice(), from_ref(&burst));
  let tail = done_frame(9);
  let tail_wire = encode_wire_frame(&tail)?;
  assert_eq!(mux.push(3, &tail_wire)?.as_slice(), from_ref(&tail));
  OK
}

#[test]
fn encode_wire_frame_propagates_oversized_error_and_allows_32mib_max() -> Void {
  // A frame body just below the 32 MiB ceiling must still encode successfully.
  let near_max = vec![0u8; 32 * 1024 * 1024 - 1024];
  let near_frame = data_frame(1, 0, &near_max);
  let wire = encode_wire_frame(&near_frame)?;
  assert!(wire.len() >= 32 * 1024 * 1024 - 2048);

  // Exceeding the 32 MiB ceiling must surface an error instead of silently
  // producing an empty buffer.
  let oversized = vec![0u8; 32 * 1024 * 1024 + 64];
  let oversized_frame = data_frame(2, 0, &oversized);
  assert!(encode_wire_frame(&oversized_frame).is_err());
  OK
}

#[test]
fn pack_batch_encode_item_li_matches_builder_and_zero_copy_unpack() -> Void {
  const ITEM_CNT: usize = 64;
  let mut item_li = Vec::with_capacity(ITEM_CNT);
  for idx in 0..ITEM_CNT {
    let rel_path = format!("dir{:02}/file_{idx:03}.bin", idx / 8);
    let data = make_compressible_payload(256 + idx * 7);
    let digest = PayloadDigest::hash(&data);
    item_li.push((
      rel_path,
      1_700_000_000_000_000_000 + u64::try_from(idx).expect("fits u64"),
      digest,
      Bytes::from(data),
    ));
  }

  let encoded = PackBatch::encode_item_li_owned(&item_li)?;

  let unpacked = PackBatch::from_bytes_owned(Bytes::from(encoded.clone()))?.into_unpack()?;
  assert_eq!(unpacked.len(), ITEM_CNT);
  for ((entry, payload), (rel_path, mtime_ns, digest, data)) in unpacked.iter().zip(&item_li) {
    assert_eq!(&entry.rel_path, rel_path);
    assert_eq!(entry.mtime_ns, *mtime_ns);
    assert_eq!(&entry.digest, digest);
    assert_eq!(payload, data);
  }

  // Corrupting one payload byte must fail the per-entry BLAKE3 check.
  let body_len = PackBatch::from_bytes_owned(Bytes::from(encoded.clone()))?
    .body
    .len();
  let body_start = encoded.len().checked_sub(body_len).ok_or(Error::Protocol)?;
  let mut corrupt = encoded;
  corrupt[body_start] ^= 0xFF;
  let bad = PackBatch::from_bytes_owned(Bytes::from(corrupt))?;
  assert!(matches!(bad.into_unpack(), Err(Error::DigestMismatch)));
  OK
}

#[test]
fn compressor_decode_payload_raw_zero_copy_and_zstd_limit() -> Void {
  // Raw passthrough returns the caller's allocation untouched.
  let raw = Bytes::from_static(b"raw-passthrough-payload-without-compression");
  let out = Compressor::decode_payload(u8::from(Type::Raw), raw.clone(), raw.len())?;
  assert!(ptr::eq(out.as_ptr(), raw.as_ptr()));
  assert_eq!(out, raw);
  assert!(matches!(
    Compressor::decode_payload(u8::from(Type::Raw), raw.clone(), raw.len() - 1),
    Err(Error::Autozstd(AzError::OutputLimit(_)))
  ));

  // Zstd round-trips bit-for-bit and rejects an undersized output limit.
  let payload = make_compressible_payload(8 * 1024);
  let mut compressor = Compressor::new(None);
  let (kind, encoded) = compressor.encode_owned(payload.clone(), 0);
  assert_eq!(kind, Type::Zstd);
  assert!(encoded.len() < payload.len());

  let decoded = Compressor::decode_payload(
    u8::from(Type::Zstd),
    Bytes::from(encoded.clone()),
    payload.len(),
  )?;
  let mut envelope = Vec::with_capacity(encoded.len() + 1);
  envelope.push(u8::from(Type::Zstd));
  envelope.extend_from_slice(&encoded);
  let expect = decode(&envelope)?;
  assert_eq!(decoded.as_ref(), expect.as_slice());
  assert_eq!(expect, payload);
  assert!(matches!(
    Compressor::decode_payload(
      u8::from(Type::Zstd),
      Bytes::from(encoded),
      payload.len() - 1
    ),
    Err(Error::Autozstd(AzError::OutputLimit(_)))
  ));
  OK
}

#[test]
fn catalog_rbsr_cmp_entry_split_and_root_digest_match() -> Void {
  let subspace = SubspaceId::from_bytes([0x5A; 32]);
  let path_li = ["/a.txt", "/dir/sub/b.bin", "/z/c.dat"];
  let ts_li = [100u64, 100, 200];
  let mut catalog = SyncCatalog::new();
  let mut entry_li = Vec::with_capacity(path_li.len());
  for (idx, (text, ts)) in path_li.iter().zip(ts_li).enumerate() {
    let path = WillowPath::parse(text)?;
    let len = 1_024 * (u64::try_from(idx).expect("fits u64") + 1);
    let entry = Entry::new(
      subspace,
      path,
      Timestamp::new(ts),
      len,
      PayloadDigest::hash(text.as_bytes()),
    );
    catalog.put(CatalogEntry::live(entry.clone(), len, empty_chunk_li()));
    entry_li.push(entry);
  }

  // Half-open `[start, end)` over equal timestamps first, then timestamps.
  let range = ReconciliationRange {
    start: ReconciliationIndex::of_entry(&entry_li[0]),
    end: Some(ReconciliationIndex::of_entry(&entry_li[1])),
  };
  assert!(range.includes_entry(&entry_li[0]));
  assert!(!range.includes_entry(&entry_li[1]));
  assert!(!range.includes_entry(&entry_li[2]));

  let range = ReconciliationRange {
    start: ReconciliationIndex::of_entry(&entry_li[1]),
    end: Some(ReconciliationIndex::of_entry(&entry_li[2])),
  };
  assert!(!range.includes_entry(&entry_li[0]));
  assert!(range.includes_entry(&entry_li[1]));
  assert!(!range.includes_entry(&entry_li[2]));

  let range = ReconciliationRange {
    start: ReconciliationIndex::of_entry(&entry_li[2]),
    end: None,
  };
  assert!(!range.includes_entry(&entry_li[1]));
  assert!(range.includes_entry(&entry_li[2]));

  // Split summaries partition the parent summary exactly under XOR folding.
  let root_slice = AreaSlice {
    subspace: Some(subspace),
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
  let parent = catalog.summarise_slice(&root_slice);
  assert_eq!(parent.count, 3);
  let part_li = catalog.split_slice(&root_slice, NonZeroU8::new(3).expect("nonzero"));
  assert_eq!(part_li.len(), 3);
  let mut merged = Summary::neutral();
  for (sub_slice, summary) in &part_li {
    assert_eq!(*summary, catalog.summarise_slice(sub_slice));
    merged.combine_in_place(summary);
  }
  assert_eq!(merged.count, parent.count);
  assert_eq!(merged.size, parent.size);
  assert_eq!(merged.fingerprint, parent.fingerprint);

  // The tree root digest is deterministic and insertion-order independent.
  let root_digest = catalog.directory_root_digest(&WillowPath::root());
  assert_ne!(root_digest, PayloadDigest::ZERO);
  let mut reordered = SyncCatalog::new();
  for entry in entry_li.iter().rev() {
    reordered.put(CatalogEntry::live(
      entry.clone(),
      entry.payload_len,
      empty_chunk_li(),
    ));
  }
  assert_eq!(
    reordered.directory_root_digest(&WillowPath::root()),
    root_digest
  );
  OK
}

#[test]
fn eager_delta_push_incremental_large_file() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("delta-srv")?;
    let cli_dir = TempDir::new("delta-cli")?;
    let cli_path = cli_dir.path().join("big.bin");
    let base = make_random_payload(2 * 1024 * 1024, 0xD3A7_A000_0001);
    fs::write(&cli_path, &base)?;

    let (first_srv, first_cli) = run_push_pair(srv_dir.path(), cli_dir.path()).await?;
    assert_eq!(first_srv.root_digest, first_cli.root_digest);
    assert_eq!(fs::read(srv_dir.path().join("big.bin"))?, base);

    // Overwrite 64 KiB in the middle; the sleep advances mtime past the cache.
    let mut updated = base;
    let mid = updated.len() / 2;
    for (idx, byte) in updated[mid..mid + 64 * 1024].iter_mut().enumerate() {
      *byte = u8::try_from(idx % 256).expect("fits u8").wrapping_mul(37);
    }
    thread::sleep(Duration::from_millis(20));
    fs::write(&cli_path, &updated)?;

    let (second_srv, second_cli) = run_push_pair(srv_dir.path(), cli_dir.path()).await?;
    assert_eq!(second_srv.root_digest, second_cli.root_digest);
    let got = fs::read(srv_dir.path().join("big.bin"))?;
    assert_eq!(got.len(), updated.len());
    assert_eq!(got, updated);
    assert!(
      second_srv.reused_bytes > 1_500_000,
      "expected bulk chunk reuse, got {} bytes",
      second_srv.reused_bytes
    );
    assert!(
      second_cli.wire_bytes < 512 * 1024,
      "expected a small delta on the wire, got {} bytes",
      second_cli.wire_bytes
    );
    OK
  })
}

/// Sliding-window streaming CDC must produce exactly the same in-place chunk
/// boundaries and root as the single-buffer path, including across window refills.
#[test]
fn streaming_chunker_matches_in_memory_across_sliding_window() -> Void {
  let dir = TempDir::new("cdc-window")?;
  // > 2 MiB window forces several refills and tail carry-overs.
  let data = make_random_payload(5 * 1024 * 1024 + 12_345, 0x00C0_FFEE_0BAD_F00D);
  let path = dir.path().join("large.bin");
  fs::write(&path, &data)?;

  let (mem_root, mem_li) = chunk_bytes(&data);
  let (disk_root, disk_li) = chunk_file_streaming(&path)?;
  assert_eq!(mem_root, disk_root);
  assert_eq!(mem_li, disk_li);
  assert!(disk_li.len() > 8, "expected many CDC chunks");
  for (idx, chunk) in disk_li.iter().enumerate() {
    let start = usize::try_from(chunk.offset).expect("fits usize");
    let end = start + chunk.len as usize;
    assert_eq!(chunk.digest, chunk_digest(&data[start..end]));
    if idx > 0 {
      assert!(chunk.offset > disk_li[idx - 1].offset);
    }
  }
  OK
}

#[test]
fn adaptive_compressor_fast_only_learns_ratio_and_keeps_compressing() -> Void {
  let mut comp = Compressor::new(None);
  // Cold prior at 150 MB/s: 150/250 + 0.60 = 1.20 > 1/1.05, so Zstd is off.
  assert_eq!(comp.choice(150 * 1024 * 1024), Choice::Off);

  let chunk = make_compressible_payload(64 * 1024);
  // Unoptimized debug builds under parallel test CPU load encode slower than 16 MB/s.
  let train_bps = if cfg!(debug_assertions) {
    4 * 1024 * 1024
  } else {
    16 * 1024 * 1024
  };
  let check_bps = if cfg!(debug_assertions) {
    2 * 1024 * 1024
  } else {
    8 * 1024 * 1024
  };
  for _ in 0..24 {
    let (kind, out) = comp.encode_owned_bounded(chunk.clone(), train_bps, true);
    assert_eq!(kind, Type::Zstd);
    assert!(out.len() < chunk.len() / 2);
  }
  // The learned high compression ratio keeps Zstd active at 8 MB/s.
  assert!(matches!(comp.choice(check_bps), Choice::Level(_)));
  // The ratio model learned by `fast_only` also beats the cold `Off` baseline
  // at 150 MB/s; unoptimized debug builds encode too slowly to reach it.
  #[cfg(not(debug_assertions))]
  assert!(matches!(comp.choice(150 * 1024 * 1024), Choice::Level(_)));

  // Incompressible data is bypassed without corrupting the ratio estimates.
  for i in 0..4u64 {
    let (kind, _) = comp.encode_owned_bounded(
      make_random_payload(64 * 1024, 0xCAFE_0000 + i),
      train_bps,
      true,
    );
    assert_eq!(kind, Type::Raw);
  }

  let (kind, out) = comp.encode_owned_bounded(chunk.clone(), train_bps, true);
  assert_eq!(kind, Type::Zstd);
  assert!(out.len() < chunk.len() / 2);
  OK
}

#[test]
fn push_compressible_file_keeps_zstd_under_wan_pace() -> Void {
  Runtime::new()?.block_on(async {
    let srv_dir = TempDir::new("wan-srv")?;
    let cli_dir = TempDir::new("wan-cli")?;
    // Uniform ~50% compressibility at a 4 KiB stride: every FastCDC chunk
    // (16..128 KiB) mixes compressible and random bytes, so no chunk lands
    // entirely inside a purely-random hole while the compressed wire volume
    // still clears the warm net-speed threshold.
    let fill = make_compressible_payload(2048);
    let mut payload = Vec::with_capacity(3 * 1024 * 1024);
    for blk_idx in 0..768u64 {
      payload.extend_from_slice(&fill);
      payload.extend_from_slice(&make_random_payload(2048, 0x5A7D_0000 + blk_idx));
    }
    assert_eq!(payload.len(), 3 * 1024 * 1024);
    fs::write(cli_dir.path().join("mixed.bin"), &payload)?;

    let mut srv_cfg = SyncConfig::new(srv_dir.path().to_path_buf());
    srv_cfg.pin_cpu = false;
    let mut cli_cfg = SyncConfig::new(cli_dir.path().to_path_buf());
    cli_cfg.pin_cpu = false;
    cli_cfg.upload_limit_kbps = 64_000;
    cli_cfg.compression_level = None;
    cli_cfg.compress_disabled = false;

    let srv_auth = StandaloneSecretAuth::with_node_seed(b"hotpath-secret", b"srv-node");
    let cli_auth = StandaloneSecretAuth::with_node_seed(b"hotpath-secret", b"cli-node");
    let srv_conn = bind_listener(loopback_addr(), &srv_cfg).await?;
    let peer_addr_li = srv_conn.local_addr_li();
    let srv_task = spawn_local(async move { serve_conn(srv_conn, srv_cfg, srv_auth).await });
    let cli_stats = run_push(peer_addr_li, cli_cfg, cli_auth).await?;
    let _srv_stats = srv_task
      .await
      .map_err(|_| anyhow!("server task panicked"))??;

    assert_eq!(fs::read(srv_dir.path().join("mixed.bin"))?, payload);
    assert!(
      cli_stats.zstd_frame_cnt > 0,
      "expected compressed frames, got 0"
    );
    // In unoptimized debug builds pure-Rust mzstd is slower than the 16 MiB/s
    // warm-up floor, so autozstd legitimately disables compression after the
    // first timing sample; enforce the full WAN ratio invariant in release.
    #[cfg(not(debug_assertions))]
    {
      assert!(
        cli_stats.zstd_frame_cnt >= 32,
        "expected >= 32 zstd frames, got {}",
        cli_stats.zstd_frame_cnt
      );
      // Manifest metadata carrying random BLAKE3 chunk hashes may stay raw.
      assert!(
        cli_stats.raw_frame_cnt <= 2,
        "expected at most manifest metadata raw frames, got {}",
        cli_stats.raw_frame_cnt
      );
      assert!(cli_stats.compressed_bytes < (cli_stats.logical_bytes * 2) / 3);
      assert!(cli_stats.wire_bytes < (cli_stats.logical_bytes * 2) / 3);
    }
    OK
  })
}

#[test]
fn rbsr_tombstone_differs_from_empty_file_and_handles_inverted_slice() -> Void {
  let entry = Entry {
    subspace: SubspaceId::from_bytes([1u8; 32]),
    path: WillowPath::parse("zero-or-deleted")?,
    timestamp: Timestamp::new(100),
    payload_len: 0,
    payload_digest: PayloadDigest::ZERO,
  };
  let live = CatalogEntry::live(entry.clone(), 0, empty_chunk_li());
  let tomb = CatalogEntry::tombstone_entry(entry);
  assert_ne!(live.fingerprint, tomb.fingerprint);

  let mut catalog = SyncCatalog::new();
  catalog.put(live);
  let start = ReconciliationIndex {
    timestamp: Timestamp::new(200),
    path: WillowPath::parse("z")?,
    subspace: SubspaceId::from_bytes([2u8; 32]),
  };
  let end = ReconciliationIndex {
    timestamp: Timestamp::new(10),
    path: WillowPath::parse("a")?,
    subspace: SubspaceId::from_bytes([1u8; 32]),
  };
  let inverted = AreaSlice {
    subspace: None,
    path_prefix: WillowPath::root(),
    range: ReconciliationRange {
      start,
      end: Some(end),
    },
  };
  assert_eq!(catalog.iter_slice(&inverted).count(), 0);
  OK
}
