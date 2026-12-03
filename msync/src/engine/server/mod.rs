mod handler;
mod handshake;
mod manifest;

use std::{
  collections::VecDeque,
  mem,
  rc::Rc,
  time::{Duration, Instant},
};

use bytes::Bytes;
use handler::{
  ChunkNeedReq, ServerPeer, handle_chunk_need, handle_get_sig, handle_pack_need, handle_rbsr_req,
  queue_small_need,
};
use handshake::server_handshake;
use hio::{Either, select, time::timeout};
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use log::debug;
use manifest::{apply_manifest_entry_li, apply_tombstone, pump_queued_large_pushes};
use mpath_core::StreamClass;
use mpath_hio::{HioMpConn, MpShardHandle, SlabPage};
use mpath_link::AsyncLink;

use crate::{
  Error, Result,
  auth::SyncAuth,
  catalog::CatalogEntry,
  engine::{
    SyncConfig, SyncStats,
    client::{decompress_manifest, transfer_io_timeout},
    common::{
      EarlyDataFrame, InboundChunkSig, MAX_RX_PIPELINE, PackApply, PendingSig, ProgressHandle,
      TransferCtx, TxScheduler, run_opt_stall,
    },
  },
  ignore::IgnoreConfig,
  model::Path as WillowPath,
  pipeline::{ComputeOutput, ComputePool},
  proto::SyncFrame,
  slab::PackBatchEntry,
  space::SyncScope,
};

/// Upper bound on pack frames held while waiting for their manifest.
const MAX_DEFERRED_PACK_CNT: usize = 64;
/// Upper bound on decoded payload bytes held in deferred pack frames (24 MiB).
const MAX_DEFERRED_PACK_BYTE_CNT: usize = 24 * 1024 * 1024;
const SERVER_WAIT_SLICE: Duration = Duration::from_secs(2);
const SERVER_RETRY_SLICE: Duration = Duration::from_millis(250);

struct DeferredPack {
  entry_li: Vec<(PackBatchEntry, Bytes)>,
  byte_cnt: usize,
}

struct ServerRxState {
  pending_small_push_set: HashSet<WillowPath>,
  queued_large_push: VecDeque<(u32, CatalogEntry)>,
  pending_sig_map: HashMap<u32, PendingSig>,
  decompress_inflight: HashSet<u64>,
  deferred_pack_li: Vec<DeferredPack>,
  deferred_pack_byte_cnt: usize,
  done_received: bool,
  dirty: bool,
}

impl ServerRxState {
  fn new() -> Self {
    Self {
      pending_small_push_set: HashSet::new(),
      queued_large_push: VecDeque::new(),
      pending_sig_map: HashMap::new(),
      decompress_inflight: HashSet::new(),
      deferred_pack_li: Vec::new(),
      deferred_pack_byte_cnt: 0,
      done_received: false,
      dirty: false,
    }
  }

  fn is_complete(&self, ctx: &TransferCtx, tx_sched: &TxScheduler) -> bool {
    self.done_received
      && ctx.active_dl_map.is_empty()
      && self.queued_large_push.is_empty()
      && self.pending_small_push_set.is_empty()
      && self.deferred_pack_li.is_empty()
      && self.pending_sig_map.is_empty()
      && self.decompress_inflight.is_empty()
      && !tx_sched.has_pending()
  }
}

enum ServerWaitOutcome {
  Frames(Vec<(u32, SyncFrame)>),
  Compute(ComputeOutput),
  SliceTimeout,
  Eof,
}

async fn wait_wire_or_compute(
  ctx: &mut TransferCtx,
  handle: &MpShardHandle,
  wait_slice: Duration,
) -> Result<ServerWaitOutcome> {
  match select(timeout(wait_slice, handle.recv()), ctx.pool.recv()).await {
    Either::Left(Ok(Some(chunk))) => Ok(ServerWaitOutcome::Frames(
      ctx.decode_chunk_frames(handle, chunk)?,
    )),
    Either::Left(Ok(None)) => Ok(ServerWaitOutcome::Eof),
    Either::Left(Err(_)) => Ok(ServerWaitOutcome::SliceTimeout),
    Either::Right(out_res) => Ok(ServerWaitOutcome::Compute(out_res?)),
  }
}

async fn wait_wire_only(
  ctx: &mut TransferCtx,
  handle: &MpShardHandle,
  wait_slice: Duration,
) -> Result<ServerWaitOutcome> {
  match timeout(wait_slice, handle.recv()).await {
    Ok(Some(chunk)) => Ok(ServerWaitOutcome::Frames(
      ctx.decode_chunk_frames(handle, chunk)?,
    )),
    Ok(None) => Ok(ServerWaitOutcome::Eof),
    Err(_) => Ok(ServerWaitOutcome::SliceTimeout),
  }
}

async fn handle_server_compute<L: AsyncLink<SlabPage> + 'static>(
  ctx: &mut TransferCtx,
  conn: &HioMpConn<L>,
  ctrl_tx: u32,
  tx_sched: &mut TxScheduler,
  state: &mut ServerRxState,
  out: ComputeOutput,
) -> Result<()> {
  let Some(unhandled) = tx_sched.finish_output(ctx, conn, out).await? else {
    return Ok(());
  };
  let ComputeOutput::DecompressChunk {
    job_id,
    file_id,
    chunk_index,
    offset,
    raw_len,
    chunk_digest,
    result,
    ..
  } = unhandled
  else {
    return Err(Error::Protocol);
  };
  state.decompress_inflight.remove(&job_id);
  if ctx
    .finish_decompressed_chunk(file_id, chunk_index, offset, raw_len, chunk_digest, result)
    .await?
    .is_some()
  {
    pump_queued_large_pushes(
      ctx,
      conn.handle(),
      ctrl_tx,
      &mut state.queued_large_push,
      &mut state.pending_sig_map,
      &mut state.decompress_inflight,
    )
    .await?;
  }
  Ok(())
}

async fn retry_stalled_active_dl<L: AsyncLink<SlabPage> + 'static>(
  ctx: &mut TransferCtx,
  conn: &HioMpConn<L>,
  ctrl_tx: u32,
  pending_sig_map: &mut HashMap<u32, PendingSig>,
) -> Result<()> {
  ctx
    .dispatch_stalled_retries(conn.handle(), ctrl_tx, conn.srtt(), pending_sig_map)
    .await
}

/// Runs one authenticated server-side sync session over an established or
/// listening `HioMpConn`.
mod dispatch;
mod run;

pub use run::run_server_conn;
