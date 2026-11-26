mod fs_io;
mod pool;
mod worker;

use std::{
  collections::HashSet as StdHashSet,
  path::PathBuf,
  sync::{Arc, Once},
};

use bytes::Bytes;
use compio::runtime::{Runtime, RuntimeBuilder};
use core_affinity::get_core_ids;
pub(crate) use fs_io::{
  async_prepare_part_with_reuse, async_read_file, async_read_file_batch, async_read_optional,
  async_read_slice_file, async_remove_optional, async_rename_part, async_save_state_file,
  async_sync_part, async_write_atomic, async_write_atomic_batch, async_write_chunk,
  is_valid_sync_rel,
};
use ihash::HashSet;
pub use pool::ComputePool;

use crate::{
  Result,
  catalog::CatalogEntry,
  chunk::{ChunkCache, ChunkMeta, DeltaPlan},
  ignore::{IgnoreConfig, IgnoreFilter},
  model::{Path as WillowPath, PayloadDigest, SubspaceId},
  slab::PackBatchEntry,
  space::BaselineMap,
};

pub(crate) const JOB_QUEUE_CAP: usize = 256;
static BACKOFF_ONCE: Once = Once::new();

/// Tunes `crossfire` lock-free channel backoff parameters once per process.
pub fn init_backoff() {
  BACKOFF_ONCE.call_once(crossfire::detect_backoff_cfg);
}

/// Builds a `compio` I/O reactor pinned to CPU core 0 when `pin_cpu` is enabled.
pub fn build_io_runtime(pin_cpu: bool) -> Result<Runtime> {
  init_backoff();
  if pin_cpu
    && let Some(core_li) = get_core_ids()
    && let Some(core0) = core_li.first()
  {
    // `compio::runtime::RuntimeBuilder::thread_affinity` requires `std::collections::HashSet`.
    let mut cpu_set = StdHashSet::new();
    cpu_set.insert(core0.id);
    return Ok(RuntimeBuilder::new().thread_affinity(cpu_set).build()?);
  }
  Ok(Runtime::new()?)
}

/// One locally indexed entry produced by a background scan worker.
#[derive(Clone, Debug)]
pub struct LocalIndexedEntry {
  pub rel_path: String,
  pub entry: CatalogEntry,
  pub mtime_ns: u64,
}

/// Compute work dispatched from the Core 0 `compio` reactor to pinned worker threads.
pub enum ComputeTask {
  ScanTree {
    job_id: u64,
    root: PathBuf,
    subdir: Option<WillowPath>,
    ignore_cfg: IgnoreConfig,
    subspace: SubspaceId,
    cache: ChunkCache,
  },
  BaselineDelete {
    job_id: u64,
    filter: IgnoreFilter,
    subdir: Option<WillowPath>,
    baseline: BaselineMap,
    seen_rel: HashSet<String>,
    subspace: SubspaceId,
    ts_ns: u64,
  },
  BuildDelta {
    job_id: u64,
    rel_path: String,
    remote_chunk_li: Arc<[ChunkMeta]>,
    local_chunk_li: Arc<[ChunkMeta]>,
  },
  CompressChunk {
    job_id: u64,
    req_id: u32,
    path: WillowPath,
    chunk_index: u32,
    offset: u64,
    digest: [u8; 32],
    raw: Vec<u8>,
  },
  DecompressChunk {
    job_id: u64,
    req_id: u32,
    path: WillowPath,
    chunk_index: u32,
    offset: u64,
    expected_digest: [u8; 32],
    comp_type: u8,
    payload: Bytes,
  },
  CompressBlob {
    job_id: u64,
    tag: u32,
    raw: Vec<u8>,
  },
  DecompressBlob {
    job_id: u64,
    tag: u32,
    comp_type: u8,
    payload: Bytes,
    max_len: usize,
  },
  PackSmallBatch {
    job_id: u64,
    batch_id: u32,
    item_li: Vec<(String, u64, PayloadDigest, Bytes)>,
  },
  UnpackSmallBatch {
    job_id: u64,
    batch_id: u32,
    comp_type: u8,
    payload: Bytes,
  },
  VerifyFileRoot {
    job_id: u64,
    path: PathBuf,
    expected_root: PayloadDigest,
  },
}

/// Result returned from a compute worker back to the Core 0 reactor.
pub enum ComputeOutput {
  ScanTree {
    job_id: u64,
    cache: ChunkCache,
    result: Result<(Vec<LocalIndexedEntry>, IgnoreFilter)>,
  },
  BaselineDelete {
    job_id: u64,
    tombstone_li: Vec<CatalogEntry>,
  },
  BuildDelta {
    job_id: u64,
    rel_path: String,
    plan: DeltaPlan,
  },
  CompressChunk {
    job_id: u64,
    req_id: u32,
    path: WillowPath,
    chunk_index: u32,
    offset: u64,
    raw_len: u32,
    digest: [u8; 32],
    comp_type: u8,
    payload: Bytes,
  },
  DecompressChunk {
    job_id: u64,
    req_id: u32,
    path: WillowPath,
    chunk_index: u32,
    offset: u64,
    result: Result<Bytes>,
  },
  CompressBlob {
    job_id: u64,
    tag: u32,
    comp_type: u8,
    raw_len: u32,
    payload: Bytes,
  },
  DecompressBlob {
    job_id: u64,
    tag: u32,
    result: Result<Bytes>,
  },
  PackSmallBatch {
    job_id: u64,
    result: Result<Vec<(u32, u8, u32, Bytes)>>,
  },
  UnpackSmallBatch {
    job_id: u64,
    batch_id: u32,
    result: Result<Vec<(PackBatchEntry, Bytes)>>,
  },
  VerifyFileRoot {
    job_id: u64,
    result: Result<()>,
  },
}

impl ComputeOutput {
  /// Returns the job identifier associated with this compute output.
  #[must_use]
  pub const fn job_id(&self) -> u64 {
    match self {
      Self::ScanTree { job_id, .. }
      | Self::BaselineDelete { job_id, .. }
      | Self::BuildDelta { job_id, .. }
      | Self::CompressChunk { job_id, .. }
      | Self::DecompressChunk { job_id, .. }
      | Self::CompressBlob { job_id, .. }
      | Self::DecompressBlob { job_id, .. }
      | Self::PackSmallBatch { job_id, .. }
      | Self::UnpackSmallBatch { job_id, .. }
      | Self::VerifyFileRoot { job_id, .. } => *job_id,
    }
  }
}
