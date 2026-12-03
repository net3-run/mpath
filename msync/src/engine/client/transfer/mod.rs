use std::{
  mem,
  time::{Duration, Instant},
};

use bytes::Bytes;
use hio::{Either, select, time::timeout};
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use log::debug;
use mpath_core::StreamClass;
use mpath_hio::{HioMpConn, MpShardHandle, SlabPage};
use mpath_link::AsyncLink;

use crate::{
  Error, Result,
  catalog::CatalogEntry,
  chunk::SMALL_FILE_MAX,
  engine::{
    SyncConfig,
    client::plan::{SyncPlan, queue_push_entry},
    common::{
      EarlyDataFrame, InboundChunkSig, MAX_ACTIVE_LARGE_FILES, MAX_EAGER_PUSH_BYTES,
      MAX_RX_PIPELINE, PendingSig, TransferCtx, TxScheduler, all_chunk_index_li, random_nonce,
      selection_index_li,
    },
  },
  model::{Path as WillowPath, PayloadDigest, SubspaceId},
  pipeline::{
    ComputeOutput, ComputePool, ComputeTask, async_write_atomic_batch, is_valid_sync_rel,
  },
  proto::{ChunkSelection, SyncEntryMeta, SyncFrame, decode_manifest_list},
  slab::DECODE_LIMIT_MAX,
  space::SyncScope,
};

const STALL_TIMEOUT_MARGIN: Duration = Duration::from_secs(2);
const CLIENT_WAIT_SLICE: Duration = Duration::from_secs(2);
const PACK_NEED_BATCH_MAX: usize = 512;
const PROGRESS_STEP_BYTE: u64 = 32 * 1024;
const EAGER_SUPPRESS_MIN: Duration = Duration::from_millis(250);
/// Below this smoothed RTT, trading one control round trip for an authenticated
/// chunk signature is cheaper than re-reading the whole file after download.
const SIG_FIRST_SRTT_MAX: Duration = Duration::from_millis(20);

/// Control and data stream identifiers opened by the client sync session.
#[derive(Clone, Copy)]
pub(crate) struct ClientStreams {
  pub ctrl_tx: u32,
  pub high_tx: u32,
}

pub(crate) fn transfer_io_timeout(cfg: &SyncConfig) -> Duration {
  if cfg.stall_timeout.is_zero() {
    cfg.io_timeout
  } else {
    cfg
      .io_timeout
      .max(cfg.stall_timeout.saturating_add(STALL_TIMEOUT_MARGIN))
  }
}

struct ClientPullState {
  pending_small_pull_set: HashSet<WillowPath>,
  pending_sig_map: HashMap<u32, PendingSig>,
  decompress_inflight: HashSet<u64>,
  next_large_idx: usize,
  next_need_id: u32,
  /// Fetch the chunk signature before the payload on low-latency paths.
  sig_first: bool,
}

impl ClientPullState {
  fn new(sig_first: bool) -> Self {
    Self {
      pending_small_pull_set: HashSet::new(),
      pending_sig_map: HashMap::new(),
      decompress_inflight: HashSet::new(),
      next_large_idx: 0,
      next_need_id: 1,
      sig_first,
    }
  }

  fn alloc_need_id(&mut self) -> u32 {
    let id = self.next_need_id;
    self.next_need_id = self.next_need_id.wrapping_add(1).max(1);
    id
  }

  fn is_done(&self, ctx: &TransferCtx, plan: &SyncPlan) -> bool {
    self.next_large_idx >= plan.pull_large_li.len()
      && self.pending_small_pull_set.is_empty()
      && self.pending_sig_map.is_empty()
      && ctx.active_dl_map.is_empty()
      && self.decompress_inflight.is_empty()
  }
}

enum ClientWaitOutcome {
  Frames(Vec<(u32, SyncFrame)>),
  Compute(ComputeOutput),
  SliceTimeout,
  Eof,
}

mod execute;
mod pull;
mod select;

pub(crate) use execute::{decompress_manifest, execute_sync};
pub(crate) use select::map_remote_error;
