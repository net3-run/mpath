mod ctx;
mod progress;
mod rx_chunk;
mod transfer;
pub(crate) mod tx_sched;

use std::{
  cell::Cell,
  fs::remove_file,
  path::{Path as FsPath, PathBuf},
  rc::Rc,
  time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use bytes::Bytes;
pub(crate) use ctx::FinalizeReq;
pub use ctx::TransferCtx;
use getrandom::fill as rand_fill;
use ihash::HashSet;
use mpath_core::StreamClass;
pub(crate) use progress::{ProgressHandle, run_opt_stall};
use qio::{fs::File, time::sleep};
pub(crate) use transfer::PackApply;
pub(crate) use tx_sched::{PooledTxReq, TxScheduler};

use crate::{
  Result,
  catalog::{CatalogEntry, SyncCatalog},
  chunk::{ChunkCache, ChunkMeta},
  model::{Entry, Path as WillowPath, PayloadDigest, SubspaceId, Timestamp},
  pipeline::async_read_optional,
  proto::ChunkSelection,
  space::BaselineMap,
};

pub(crate) const MAX_RX_PIPELINE: usize = 16;
pub(crate) const MAX_EAGER_PUSH_BYTES: usize = 24 * 1024 * 1024;
pub(crate) const MAX_ACTIVE_LARGE_FILES: usize = 16;
/// Base delay before re-requesting a stalled active download.
pub(crate) const RETRY_BASE_WAIT: Duration = Duration::from_millis(500);
/// Upper bound on eager retransmit attempts per active download.
pub(crate) const MAX_EAGER_RETRY_CNT: u8 = 4;

thread_local! {
  static NONCE_STATE: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

/// Generates a unique 64-bit nonce for staging `.msync.part.<nonce>` files.
///
/// The seed is drawn once per thread from the OS RNG; each call advances a
/// local counter through SplitMix64 without syscalls or atomics.
pub fn random_nonce() -> Result<u64> {
  let (mut seed, mut seq) = NONCE_STATE.get();
  if seq == 0 {
    let mut buf = [0u8; 8];
    rand_fill(&mut buf)?;
    seed = u64::from_le_bytes(buf);
    seq = 1;
  }
  let cur_seq = seq;
  let mut next_seq = seq.wrapping_add(1);
  if next_seq == 0 {
    next_seq = 1;
  }
  NONCE_STATE.set((seed, next_seq));

  let mut z = seed.wrapping_add(cur_seq.wrapping_mul(0x9e37_79b9_7f4a_7c15));
  z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
  z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
  Ok(z ^ (z >> 31))
}

/// Current wall-clock timestamp in nanoseconds.
#[must_use]
pub fn now_ns() -> u64 {
  SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX))
}

/// Token-bucket pacer enforcing `upload_limit_kbps` on background / seed streams.
pub struct UploadPacer {
  limit_bps: u64,
  token_avail: f64,
  burst_cap: f64,
  last_at: Instant,
}

impl UploadPacer {
  /// Creates a pacer (`0` disables rate limiting).
  #[must_use]
  pub fn new(limit_kbps: u64) -> Self {
    let limit_bps = limit_kbps.saturating_mul(1000) / 8;
    let burst_cap = (limit_bps as f64 * 0.1).max(65_536.0);
    Self {
      limit_bps,
      token_avail: burst_cap,
      burst_cap,
      last_at: Instant::now(),
    }
  }

  /// Sleeps asynchronously if needed to stay within the configured upload rate.
  pub async fn pace(&mut self, byte_cnt: usize) {
    if self.limit_bps == 0 || byte_cnt == 0 {
      return;
    }
    let now = Instant::now();
    let dt = now.saturating_duration_since(self.last_at).as_secs_f64();
    self.last_at = now;
    self.token_avail = (self.token_avail + dt * self.limit_bps as f64).min(self.burst_cap);
    self.token_avail -= byte_cnt as f64;
    if self.token_avail < 0.0 {
      let wait_secs = (-self.token_avail) / self.limit_bps as f64;
      sleep(Duration::from_secs_f64(wait_secs.min(0.25))).await;
    }
  }
}

/// Tracks wire, compression, and reuse counters during a sync session.
#[derive(Clone, Debug, Default)]
pub struct TransferCounter {
  pub wire_byte_cnt: u64,
  pub compressed_byte_cnt: u64,
  pub reused_byte_cnt: u64,
  pub pack_frame_cnt: u64,
  pub data_frame_cnt: u64,
  pub raw_frame_cnt: u64,
  pub zstd_frame_cnt: u64,
  pub conflict_cnt: u64,
}

impl TransferCounter {
  pub fn record_wire_tx(&mut self, len: usize) {
    self.wire_byte_cnt = self.wire_byte_cnt.saturating_add(len as u64);
  }

  pub fn record_wire_rx(&mut self, len: usize) {
    self.wire_byte_cnt = self.wire_byte_cnt.saturating_add(len as u64);
  }

  pub fn record_codec(&mut self, comp_type: u8, payload_len: usize) {
    self.compressed_byte_cnt = self.compressed_byte_cnt.saturating_add(payload_len as u64);
    if comp_type == 0 {
      self.raw_frame_cnt += 1;
    } else {
      self.zstd_frame_cnt += 1;
    }
  }
}

/// Chunk tracking mode for an active large-file download.
pub(crate) enum DownloadChunks {
  /// Signature-verified delta download with precomputed chunk offsets and missing set.
  Indexed {
    chunk_li: Rc<[ChunkMeta]>,
    offset_li: Rc<[u64]>,
    missing_idx_set: HashSet<u32>,
  },
  /// 0-RTT full-file download without prior signature exchange.
  FullStream {
    received_idx_set: HashSet<u32>,
    received_byte_cnt: u64,
    received_meta_li: Vec<(u32, u32, [u8; 16])>,
  },
}

/// Recovery action for an active download that stopped receiving chunks.
pub(crate) enum StalledRetry {
  /// Re-request only the missing chunk indexes.
  ChunkNeed {
    file_id: u32,
    expected_root: PayloadDigest,
    selection: ChunkSelection,
  },
  /// A full-stream download has no chunk index; fetch the authenticated
  /// signature and continue as a delta instead of retransmitting the file.
  GetSig {
    file_id: u32,
    expected_root: PayloadDigest,
  },
  /// Re-send a `GetSig` whose `ChunkSig` never arrived.
  ResendSig {
    file_id: u32,
    expected_root: PayloadDigest,
  },
  /// A pending signature exchange exhausted its retries; abort the session.
  SigExpired { file_id: u32 },
}

/// Pending 2-phase `GetSig -> ChunkSig` signature exchange on the receiver side.
pub(crate) struct PendingSig {
  pub remote: CatalogEntry,
  pub stream_class: StreamClass,
  /// When the most recent `GetSig` was sent (initial or retry).
  pub sent_at: Instant,
  /// Retry attempts already booked for this exchange.
  pub retry_cnt: u8,
}

impl PendingSig {
  pub fn new(remote: CatalogEntry, stream_class: StreamClass) -> Self {
    Self {
      remote,
      stream_class,
      sent_at: Instant::now(),
      retry_cnt: 0,
    }
  }
}

/// Inbound `ChunkSig` wire parameters passed to [`TransferCtx::complete_pending_sig`].
pub(crate) struct InboundChunkSig {
  pub file_id: u32,
  pub root_digest: PayloadDigest,
  pub chunk_avg_len: u32,
  pub comp_type: u8,
  pub payload: Bytes,
}

/// In-flight large-file staging state on the receiver side.
pub struct ActiveFileDownload {
  pub willow_path: WillowPath,
  pub rel_path: String,
  pub target_path: PathBuf,
  pub part_path: PathBuf,
  pub part_file: File,
  pub entry: Entry,
  pub chunk_avg_len: u32,
  pub(crate) chunks: DownloadChunks,
  /// True when every byte was fetched (no local reuse) and each chunk digest
  /// was checked against the authenticated `ChunkSig` list, so the assembled
  /// file already implies the manifest root and the post-write BLAKE3 re-read
  /// can be skipped.
  pub(crate) root_trusted: bool,
  pub mtime_ns: u64,
  pub last_rx_at: Instant,
  pub last_retry_at: Option<Instant>,
  pub retry_cnt: u8,
  /// Chunk digests currently being decompressed for this file; a file with
  /// pending work must not be treated as stalled.
  pub(crate) decompress_inflight_cnt: u16,
  /// Removes the staging part if the download is dropped before finalization.
  pub _part_guard: PartGuard,
}

/// Best-effort cleanup for an abandoned `.msync.part.*` staging file.
#[derive(Debug)]
pub struct PartGuard {
  path: PathBuf,
}

impl PartGuard {
  #[must_use]
  pub fn new(path: PathBuf) -> Self {
    Self { path }
  }

  /// Disarms cleanup after the staging file was renamed onto its target.
  pub fn disarm(&mut self) {
    self.path = PathBuf::new();
  }
}

impl Drop for PartGuard {
  fn drop(&mut self) {
    if !self.path.as_os_str().is_empty() {
      let _ = remove_file(&self.path);
    }
  }
}

/// Early large-file data chunk buffered before its download state opens.
pub struct EarlyDataFrame {
  pub chunk_index: u32,
  pub offset: u64,
  pub raw_len: u32,
  pub chunk_digest: [u8; 16],
  pub comp_type: u8,
  pub payload: Bytes,
}

/// Loads persisted `ChunkCache`, `BaselineMap`, and warm `SyncCatalog` from
/// `<root>/.msync/`.
///
/// The catalog checkpoint is validated against the on-disk file set: entries
/// whose file vanished, changed size, or changed mtime are dropped, and stale
/// tombstones for resurrected paths are dropped too. Corrupt state falls back
/// to empty values instead of failing the session.
pub async fn load_local_state(root: &FsPath) -> Result<(ChunkCache, BaselineMap, SyncCatalog)> {
  // `open` replays a crash-left journal and checkpoints it, so the next run
  // starts from one flat index. Corrupt state falls back to an empty cache.
  let cache = ChunkCache::open(root).unwrap_or_else(|err| {
    log::warn!(
      "discarding unreadable chunk cache {}: {err}",
      ChunkCache::cache_path(root).display()
    );
    ChunkCache::new()
  });
  let base_path = BaselineMap::file_path(root);
  let mut baseline = match async_read_optional(&base_path).await? {
    Some(raw) => BaselineMap::from_bytes(&raw).unwrap_or_else(|err| {
      log::warn!(
        "discarding unreadable baseline map {}: {err}",
        base_path.display()
      );
      BaselineMap::new()
    }),
    None => BaselineMap::new(),
  };
  if let Err(err) = baseline.replay(root) {
    log::warn!(
      "discarding unreadable baseline journal {}: {err}",
      BaselineMap::journal_path(root).display()
    );
    baseline = BaselineMap::new();
  }
  let mut catalog = SyncCatalog::load(root).unwrap_or_else(|err| {
    log::warn!(
      "discarding unreadable sync catalog {}: {err}",
      SyncCatalog::catalog_path(root).display()
    );
    SyncCatalog::new()
  });
  let stale_cnt = catalog.retain_fresh(root);
  if stale_cnt > 0 {
    log::debug!("dropped {stale_cnt} stale catalog entries before the warm scan");
  }
  Ok((cache, baseline, catalog))
}

/// Saves `ChunkCache`, `BaselineMap`, and (when provided) the `SyncCatalog`
/// crash-consistently.
pub async fn save_local_state(
  root: &FsPath,
  cache: &ChunkCache,
  baseline: &BaselineMap,
  catalog: Option<&SyncCatalog>,
) -> Result<()> {
  // Checkpoint writes chunk blobs plus the flat index and truncates the
  // journal. The baseline appends only its delta journal (one fsync) instead of
  // rewriting the whole map on every save.
  cache.checkpoint(root)?;
  // Drop chunk lists orphaned by replaced or removed files. Only shards that
  // changed this session are visited; explicit `gc` still sweeps everything.
  match cache.gc_dirty(root, false) {
    Ok(stats) if stats.removed_cnt > 0 => {
      log::debug!(
        "chunk GC removed {} orphan blobs ({} bytes) from dirty shards",
        stats.removed_cnt,
        stats.freed_bytes
      );
    }
    Ok(_) => {}
    Err(err) => log::warn!("chunk GC failed: {err}"),
  }
  baseline.save(root)?;
  if let Some(catalog) = catalog {
    catalog.save(root)?;
  }
  Ok(())
}

/// Computes tombstones for paths present in `prev_catalog` (live) that
/// disappeared in `fresh_catalog`.
pub fn detect_deleted_li(
  prev_catalog: &SyncCatalog,
  fresh_catalog: &SyncCatalog,
  baseline: &BaselineMap,
  subspace: SubspaceId,
  ts_ns: u64,
) -> Vec<CatalogEntry> {
  let mut deleted_li = Vec::new();
  for (path, item) in prev_catalog.iter() {
    let rel = path.as_rel();
    let was_present = item.lengthy.entry.payload_len > 0 || baseline.get(rel).is_some();
    if !item.tombstone
      && item.lengthy.is_complete()
      && was_present
      && fresh_catalog.get(path).is_none()
    {
      let entry = Entry::new(
        subspace,
        path.clone(),
        Timestamp::new(ts_ns),
        0,
        PayloadDigest::ZERO,
      );
      deleted_li.push(CatalogEntry::tombstone_entry(entry));
    }
  }
  deleted_li
}

/// Selects the outbound stream ID matching `class`.
#[must_use]
pub const fn stream_for_class(high_stream: u32, smooth_stream: u32, class: StreamClass) -> u32 {
  match class {
    StreamClass::Smooth => smooth_stream,
    StreamClass::Control | StreamClass::Highspeed => high_stream,
  }
}

#[cfg(test)]
mod tests {
  use std::{env::temp_dir, fs};

  use qio::Runtime;

  use super::*;
  use crate::{chunk::chunk_bytes, ignore::metadata_mtime_ns, model::payload_root};

  #[test]
  fn corrupt_state_files_load_as_empty() -> Result<()> {
    let mut rnd = [0u8; 8];
    getrandom::fill(&mut rnd)?;
    let root = temp_dir().join(format!("msync-load-{:016x}", u64::from_le_bytes(rnd)));
    let cache_path = ChunkCache::cache_path(&root);
    fs::create_dir_all(cache_path.parent().expect("cache parent"))?;
    // Valid magic plus a corrupted integrity tail: the load must reject it.
    let mut cache_raw = ChunkCache::new().to_bytes();
    *cache_raw.last_mut().expect("non-empty cache") ^= 0xFF;
    fs::write(&cache_path, cache_raw)?;
    fs::write(BaselineMap::file_path(&root), b"short")?;

    let (cache, baseline, _) = Runtime::new()?.block_on(load_local_state(&root))?;
    assert!(cache.get_entry("any").is_none());
    assert!(baseline.get("any").is_none());
    fs::remove_dir_all(&root)?;
    Ok(())
  }

  #[test]
  fn catalog_round_trips_through_local_state() -> Result<()> {
    let mut rnd = [0u8; 8];
    getrandom::fill(&mut rnd)?;
    let root = temp_dir().join(format!("msync-catstate-{:016x}", u64::from_le_bytes(rnd)));
    fs::create_dir_all(&root)?;
    let file = root.join("a.txt");
    fs::write(&file, b"alpha")?;
    let mtime_ns = metadata_mtime_ns(&fs::metadata(&file)?);
    let path = WillowPath::parse("a.txt")?;
    let entry = Entry::new(
      SubspaceId::from_bytes([3; 32]),
      path.clone(),
      Timestamp::new(mtime_ns),
      5,
      payload_root(b"alpha"),
    );
    let mut catalog = SyncCatalog::new();
    catalog.merge_scan(vec![CatalogEntry::live(entry, 5, Vec::<ChunkMeta>::new())]);
    let runtime = Runtime::new()?;
    let cache = ChunkCache::new();
    let baseline = BaselineMap::new();
    runtime.block_on(save_local_state(&root, &cache, &baseline, Some(&catalog)))?;
    drop(cache);

    let (_, _, warm) = runtime.block_on(load_local_state(&root))?;
    assert_eq!(
      warm.to_bytes(),
      catalog.to_bytes(),
      "warm load must round-trip"
    );

    // A changed file size invalidates the persisted entry at load.
    fs::write(&file, b"alpha changed")?;
    let (_, _, stale) = runtime.block_on(load_local_state(&root))?;
    assert!(stale.get(&path).is_none(), "stale entry must be dropped");

    // Saving the warm catalog after the merge persists the new state.
    let scan = {
      let meta = fs::metadata(&file)?;
      let data = fs::read(&file)?;
      let size = data.len() as u64;
      let (digest, chunk_li) = chunk_bytes(&data);
      let fresh = Entry::new(
        SubspaceId::from_bytes([3; 32]),
        path.clone(),
        Timestamp::new(metadata_mtime_ns(&meta)),
        size,
        digest,
      );
      vec![CatalogEntry::live(fresh, size, chunk_li)]
    };
    catalog.merge_scan(scan);
    runtime.block_on(save_local_state(
      &root,
      &ChunkCache::new(),
      &baseline,
      Some(&catalog),
    ))?;
    let (_, _, reloaded) = runtime.block_on(load_local_state(&root))?;
    assert_eq!(reloaded.to_bytes(), catalog.to_bytes());
    fs::remove_dir_all(&root)?;
    Ok(())
  }
}
