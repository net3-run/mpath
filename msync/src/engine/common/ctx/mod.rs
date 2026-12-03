use std::{
  cell::Cell,
  mem,
  path::{Path as FsPath, PathBuf},
  rc::Rc,
  thread::{Builder as ThreadBuilder, JoinHandle},
  time::{Duration, Instant},
};

use getrandom::fill as rand_fill;
use hio::{
  chan::{AsyncRx, mpsc},
  fs::{File, metadata as fs_metadata},
  time::timeout,
};
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use mpath_core::{Chunk, SessionStats, StreamClass};
use mpath_hio::{HioMpConn, MpShardHandle, SlabPage};
use mpath_link::AsyncLink;

use crate::{
  Error, Result,
  auth::SyncAuth,
  catalog::{CatalogEntry, SyncCatalog},
  chunk::{ChunkCache, DeltaPlan, FileChunkIndex, empty_chunk_li, rc_chunk_li},
  engine::common::{
    ActiveFileDownload, DownloadChunks, EarlyDataFrame, MAX_EAGER_RETRY_CNT, PartGuard, PendingSig,
    RETRY_BASE_WAIT, StalledRetry, TransferCounter, UploadPacer, load_local_state, now_ns,
    random_nonce, save_local_state,
  },
  ignore::{IgnoreConfig, IgnoreFilter, STATE_DIR, ScanStreamMsg, ScannedFile},
  model::{Entry, Path as WillowPath, PayloadDigest, SubspaceId, Timestamp},
  pipeline::{
    ComputeOutput, ComputePool, ComputeTask, JOB_QUEUE_CAP, LocalIndexedEntry,
    apply_baseline_delete, async_prepare_part_with_reuse, async_remove_optional, async_rename_part,
    async_sync_part, is_valid_sync_rel, set_open_file_mtime,
  },
  proto::{
    ChunkSelection, ConflictPolicy, PROTO_VERSION, StreamFrameMux, SyncEntryMeta, SyncFrame,
    SyncMode, encode_manifest_list, encode_wire_frame,
  },
  space::{BaselineMap, part_path_for_target, rel_to_fs_path},
};

const NET_SPEED_WARM_WIRE_MIN: u64 = 256 * 1024;
const WALK_STREAM_CAP: usize = 256;
const MANIFEST_BATCH_BYTE_BUDGET: usize = 2 * 1024 * 1024;

/// Handle returned by [`TransferCtx::start_scan_local_tree`] tying a streaming
/// parallel directory walk to its target Willow subspace.
pub struct ScanJob {
  rx: Option<AsyncRx<mpsc::Ring<ScanStreamMsg>>>,
  handle: Option<JoinHandle<()>>,
  filter: Option<IgnoreFilter>,
  subspace: SubspaceId,
}

impl Drop for ScanJob {
  fn drop(&mut self) {
    // Drop receiver before joining so a blocked walker unblocks and exits immediately.
    self.rx.take();
    if let Some(handle) = self.handle.take() {
      let _ = handle.join();
    }
  }
}

/// Parameters for the client-side `AuthChallenge -> HandshakeReq -> HandshakeAck` flow.
pub(crate) struct ClientHandshakeReq<'a> {
  pub scope_prefix: &'a WillowPath,
  pub mode: SyncMode,
  pub conflict_policy: ConflictPolicy,
  pub io_timeout: Duration,
}

/// Parameters for promoting a fully written staging file to its final path.
pub(crate) struct FinalizeReq<'a> {
  pub part_file: File,
  pub part_path: &'a FsPath,
  pub target_path: &'a FsPath,
  pub rel_path: &'a str,
  pub expected_root: PayloadDigest,
  pub mtime_ns: u64,
  /// `false` skips the whole-file BLAKE3 re-read when every chunk digest was
  /// already checked against the authenticated chunk list.
  pub verify_root: bool,
}

/// Shared session state owning the pinned `ComputePool`, catalog, caches,
/// counters, pacer, and active staging downloads.
pub struct TransferCtx {
  pub root: PathBuf,
  pub pool: ComputePool,
  pub catalog: SyncCatalog,
  /// Warm checkpoint awaiting the first full-tree scan; a scoped or watch
  /// session never adopts it.
  warm_catalog: SyncCatalog,
  /// Whether the session catalog covers the whole tree and may be persisted.
  persist_catalog: bool,
  pub cache: ChunkCache,
  pub baseline: BaselineMap,
  pub ignore_filter: Option<IgnoreFilter>,
  pub counter: TransferCounter,
  pub pacer: UploadPacer,
  pub mux: StreamFrameMux,
  pub active_dl_map: HashMap<u32, ActiveFileDownload>,
  pub early_data_map: HashMap<u32, Vec<EarlyDataFrame>>,
  pub early_data_bytes: usize,
  /// Total buffered early frames (bounds zero-byte frame floods).
  pub early_data_frame_cnt: usize,
  pub remote_meta_map: HashMap<WillowPath, CatalogEntry>,
  local_id_to_path: HashMap<u32, WillowPath>,
  path_to_local_id: HashMap<WillowPath, u32>,
  next_local_file_id: u32,
  remote_id_to_path: HashMap<u32, WillowPath>,
  path_to_remote_id: HashMap<WillowPath, u32>,
  pub created_dir_set: HashSet<PathBuf>,
  pub next_req_id: u32,
  pub logical_progress: Rc<Cell<u64>>,
}

mod ids;
mod io;
mod scan;
mod state;

/// Re-sends or expires pending `GetSig` exchanges that never produced a
/// `ChunkSig`, using the same exponential backoff as active downloads.
pub fn stalled_sig_retry_li(
  pending_sig_map: &mut HashMap<u32, PendingSig>,
  base: Duration,
  now: Instant,
) -> Vec<StalledRetry> {
  let mut retry_li = Vec::new();
  for (&file_id, pending) in pending_sig_map.iter_mut() {
    let wait = base.saturating_mul(1u32 << pending.retry_cnt.min(3));
    if pending.sent_at.elapsed() < wait {
      continue;
    }
    if pending.retry_cnt >= MAX_EAGER_RETRY_CNT {
      retry_li.push(StalledRetry::SigExpired { file_id });
      continue;
    }
    pending.sent_at = now;
    pending.retry_cnt = pending.retry_cnt.saturating_add(1);
    retry_li.push(StalledRetry::ResendSig {
      file_id,
      expected_root: pending.remote.lengthy.entry.payload_digest,
    });
  }
  retry_li
}
