mod fs_io;
mod pool;
mod worker;

use std::path::PathBuf;

use bytes::Bytes;
pub(crate) use fs_io::{
  async_prepare_part_with_reuse, async_read_file, async_read_file_batch, async_read_optional,
  async_read_slice_file, async_remove_optional, async_rename_part, async_save_state_file,
  async_sync_part, async_write_atomic, async_write_atomic_batch, async_write_chunk,
  is_valid_sync_rel,
};
pub use pool::ComputePool;
use qio::{
  PlatPlatform, Runtime, RuntimeBuilder,
  topo::{Platform, Topology},
};
pub use worker::apply_baseline_delete;

use crate::{
  Result,
  catalog::CatalogEntry,
  chunk::ChunkMeta,
  ignore::{IgnoreConfig, IgnoreFilter, ScannedFile},
  model::{Path as WillowPath, PayloadDigest},
  slab::PackBatchEntry,
};

pub(crate) const JOB_QUEUE_CAP: usize = 256;

/// Builds a `qio` I/O reactor pinned to CPU core 0 when `pin_cpu` is enabled.
///
/// Topology probing or the pinned build may fail on restricted hosts, so both
/// fall back to an unpinned runtime instead of aborting the process.
pub fn build_io_runtime(pin_cpu: bool) -> Result<Runtime> {
  if pin_cpu
    && let Ok(topo) = PlatPlatform::probe_topo()
    && let Some(core0) = topo.allowed_cpu_li().first()
    && let Ok(rt) = RuntimeBuilder::new().pin_cpu(core0.id).build()
  {
    return Ok(rt);
  }
  Ok(Runtime::new()?)
}

/// One locally indexed entry produced by tree walk + chunk fan-out.
#[derive(Clone, Debug)]
pub struct LocalIndexedEntry {
  pub rel_path: String,
  pub entry: CatalogEntry,
}

/// Compute work dispatched from the Core 0 `qio` reactor to pinned worker threads.
pub enum ComputeTask {
  WalkTree {
    job_id: u64,
    root: PathBuf,
    subdir: Option<WillowPath>,
    ignore_cfg: IgnoreConfig,
  },
  ChunkFile {
    job_id: u64,
    idx: usize,
    path: PathBuf,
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
  WalkTree {
    job_id: u64,
    result: Result<(Vec<ScannedFile>, IgnoreFilter)>,
  },
  ChunkFile {
    job_id: u64,
    idx: usize,
    result: Result<(PayloadDigest, Vec<ChunkMeta>)>,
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
      Self::WalkTree { job_id, .. }
      | Self::ChunkFile { job_id, .. }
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
