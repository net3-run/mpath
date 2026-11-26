mod ctx;
mod rx_chunk;
mod transfer;

use std::{
  path::{Path as FsPath, PathBuf},
  sync::{
    Arc, OnceLock,
    atomic::{AtomicU64, Ordering},
  },
  time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use bytes::Bytes;
pub use ctx::TransferCtx;
use getrandom::fill as rand_fill;
use ihash::HashSet;
use mpath_core::StreamClass;
use qio::{fs::File, time::sleep};
pub(crate) use transfer::PackApply;

use crate::{
  Result,
  catalog::{CatalogEntry, SyncCatalog},
  chunk::{ChunkCache, ChunkMeta},
  model::{Entry, Path as WillowPath, PayloadDigest, SubspaceId, Timestamp},
  pipeline::{async_read_optional, async_save_state_file},
  space::{BaselineMap, willow_to_rel_path},
};

pub(crate) const MAX_RX_PIPELINE: usize = 32;
pub(crate) const MAX_EAGER_PUSH_BYTES: usize = 24 * 1024 * 1024;

static NONCE_SEED: OnceLock<u64> = OnceLock::new();
static NONCE_SEQ: AtomicU64 = AtomicU64::new(1);

fn seed_nonce() -> Result<u64> {
  if let Some(&seed) = NONCE_SEED.get() {
    return Ok(seed);
  }
  let mut buf = [0u8; 8];
  rand_fill(&mut buf)?;
  Ok(*NONCE_SEED.get_or_init(|| u64::from_le_bytes(buf)))
}

/// Generates a unique 64-bit nonce for staging `.msync.part.<nonce>` files.
///
/// The seed is drawn once from the OS RNG; each call is a SplitMix64 step over
/// an atomic counter, avoiding a syscall per nonce while staying collision-free.
pub fn random_nonce() -> Result<u64> {
  let seed = seed_nonce()?;
  let seq = NONCE_SEQ.fetch_add(1, Ordering::Relaxed);
  let mut z = seed.wrapping_add(seq.wrapping_mul(0x9e37_79b9_7f4a_7c15));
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

/// In-flight large-file staging state on the receiver side.
pub struct ActiveFileDownload {
  pub willow_path: WillowPath,
  pub rel_path: String,
  pub target_path: PathBuf,
  pub part_path: PathBuf,
  pub part_file: File,
  pub entry: Entry,
  pub chunk_li: Arc<[ChunkMeta]>,
  pub missing_idx_set: HashSet<u32>,
  pub mtime_ns: u64,
}

/// Early large-file data chunk buffered before its `ManifestBatch` arrives.
pub struct EarlyDataFrame {
  pub chunk_index: u32,
  pub offset: u64,
  pub chunk_digest: [u8; 32],
  pub comp_type: u8,
  pub payload: Bytes,
}

/// Loads persisted `ChunkCache` and `BaselineMap` from `<root>/.msync/`.
pub async fn load_local_state(root: &FsPath) -> Result<(ChunkCache, BaselineMap)> {
  let cache_path = ChunkCache::cache_path(root);
  let cache = match async_read_optional(&cache_path).await? {
    Some(raw) => ChunkCache::from_bytes(&raw).unwrap_or_default(),
    None => ChunkCache::new(),
  };
  let base_path = BaselineMap::file_path(root);
  let baseline = match async_read_optional(&base_path).await? {
    Some(raw) => BaselineMap::from_bytes(&raw).unwrap_or_default(),
    None => BaselineMap::new(),
  };
  Ok((cache, baseline))
}

/// Saves `ChunkCache` and `BaselineMap` atomically via `qio::fs`.
pub async fn save_local_state(
  root: &FsPath,
  cache: &ChunkCache,
  baseline: &BaselineMap,
) -> Result<()> {
  async_save_state_file(
    &ChunkCache::cache_path(root),
    cache.to_bytes(),
    random_nonce()?,
  )
  .await?;
  async_save_state_file(
    &BaselineMap::file_path(root),
    baseline.to_bytes(),
    random_nonce()?,
  )
  .await?;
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
    let rel = willow_to_rel_path(path);
    let was_present = item.lengthy.entry.payload_len > 0 || baseline.get(&rel).is_some();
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
