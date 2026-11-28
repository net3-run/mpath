use std::{
  mem,
  time::{Duration, Instant},
};

use bytes::Bytes;
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use log::debug;
use mpath_core::StreamClass;
use mpath_link::AsyncLink;
use mpath_qio::{MpShardHandle, QioMpConn, SlabPage};
use qio::{Either, select, time::timeout};

use crate::{
  Error, Result,
  catalog::CatalogEntry,
  chunk::{SMALL_FILE_MAX, empty_chunk_li},
  engine::{
    SyncConfig,
    client::plan::{SyncPlan, queue_push_entry},
    common::{
      EarlyDataFrame, InboundChunkSig, MAX_ACTIVE_LARGE_FILES, MAX_EAGER_PUSH_BYTES,
      MAX_RX_PIPELINE, PendingSig, StalledRetry, TransferCtx, TxScheduler, random_nonce,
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

async fn wait_client_wire_or_compute(
  ctx: &mut TransferCtx,
  handle: &MpShardHandle,
  wait_slice: Duration,
) -> Result<ClientWaitOutcome> {
  match select(timeout(wait_slice, handle.recv()), ctx.pool.recv()).await {
    Either::Left(Ok(Some(chunk))) => {
      ctx.counter.record_wire_rx(chunk.data.len());
      let mut out: Vec<(u32, SyncFrame)> = ctx
        .mux
        .push_bytes(chunk.stream, chunk.data)?
        .into_iter()
        .map(|f| (chunk.stream, f))
        .collect();
      out.extend(ctx.try_recv_frame_batch(handle)?);
      Ok(ClientWaitOutcome::Frames(out))
    }
    Either::Left(Ok(None)) => Ok(ClientWaitOutcome::Eof),
    Either::Left(Err(_)) => Ok(ClientWaitOutcome::SliceTimeout),
    Either::Right(out_res) => Ok(ClientWaitOutcome::Compute(out_res?)),
  }
}

async fn pump_large_pulls(
  ctx: &mut TransferCtx,
  handle: &MpShardHandle,
  ctrl_tx: u32,
  plan: &SyncPlan,
  pull_state: &mut ClientPullState,
) -> Result<()> {
  while ctx.active_dl_map.len() + pull_state.pending_sig_map.len() < MAX_ACTIVE_LARGE_FILES
    && pull_state.next_large_idx < plan.pull_large_li.len()
  {
    let large = &plan.pull_large_li[pull_state.next_large_idx];
    pull_state.next_large_idx += 1;

    let path = large.lengthy.entry.path.clone();
    let file_id = ctx.remote_id_by_path(&path).ok_or(Error::Protocol)?;
    let target_rel = plan
      .conflict_remap
      .get(&path)
      .cloned()
      .unwrap_or_else(|| path.as_rel().to_owned());
    let has_local_baseline = !plan.conflict_remap.contains_key(&path)
      && ctx.catalog.get(&path).is_some_and(|e| {
        !e.tombstone
          && e.lengthy.is_complete()
          && e.lengthy.entry.payload_len as usize > SMALL_FILE_MAX
      });
    let rid = pull_state.alloc_need_id();
    let mut staged_remote = large.clone();
    if plan.conflict_remap.contains_key(&path) {
      staged_remote.lengthy.entry.path = WillowPath::parse(&target_rel)?;
    }
    if has_local_baseline || pull_state.sig_first {
      // The authenticated chunk signature lets every chunk digest be checked
      // against an authenticated list, so a full download needs no post-write
      // whole-file BLAKE3 re-read. On a low-latency path this trades one
      // control RTT for a second full read + hash on the receiver. A local
      // baseline always takes this path because chunk-level reuse needs the
      // signature, regardless of RTT.
      pull_state.pending_sig_map.insert(
        file_id,
        PendingSig::new(staged_remote, StreamClass::Highspeed),
      );
      ctx
        .send_frame(
          handle,
          ctrl_tx,
          &SyncFrame::GetSig {
            req_id: rid,
            file_id,
            expected_root: large.lengthy.entry.payload_digest,
          },
        )
        .await?;
    } else {
      let mut active = ctx.begin_full_download(file_id, &staged_remote).await?;
      active.willow_path = path;
      ctx.active_dl_map.insert(file_id, active);
      ctx
        .drain_early_data(file_id, &mut pull_state.decompress_inflight)
        .await?;
      ctx
        .send_frame(
          handle,
          ctrl_tx,
          &SyncFrame::ChunkNeed {
            req_id: rid,
            file_id,
            expected_root: large.lengthy.entry.payload_digest,
            stream_class: StreamClass::Highspeed,
            retry: false,
            selection: ChunkSelection::FullFile,
          },
        )
        .await?;
    }
  }
  Ok(())
}

/// Re-requests chunks for pulls that stopped receiving data. A full-stream
/// download switches to an authenticated `GetSig` so only missing blocks are
/// retransmitted instead of the whole file.
async fn retry_stalled_pulls(
  ctx: &mut TransferCtx,
  handle: &MpShardHandle,
  ctrl_tx: u32,
  conn: &QioMpConn<impl AsyncLink<SlabPage> + 'static>,
  pull_state: &mut ClientPullState,
) -> Result<()> {
  for action in ctx.stalled_retry_li(conn.srtt(), &mut pull_state.pending_sig_map) {
    match action {
      StalledRetry::ChunkNeed {
        file_id,
        expected_root,
        selection,
      } => {
        let req_id = pull_state.alloc_need_id();
        ctx
          .send_frame(
            handle,
            ctrl_tx,
            &SyncFrame::ChunkNeed {
              req_id,
              file_id,
              expected_root,
              stream_class: StreamClass::Highspeed,
              retry: true,
              selection,
            },
          )
          .await?;
      }
      StalledRetry::GetSig {
        file_id,
        expected_root,
      } => {
        let Some(active) = ctx.active_dl_map.remove(&file_id) else {
          continue;
        };
        ctx.discard_early_data(file_id);
        let remote = CatalogEntry::live_with_avg(
          active.entry.clone(),
          active.entry.payload_len,
          active.chunk_avg_len,
          empty_chunk_li(),
        );
        pull_state
          .pending_sig_map
          .insert(file_id, PendingSig::new(remote, StreamClass::Highspeed));
        let req_id = pull_state.alloc_need_id();
        ctx
          .send_frame(
            handle,
            ctrl_tx,
            &SyncFrame::GetSig {
              req_id,
              file_id,
              expected_root,
            },
          )
          .await?;
      }
      StalledRetry::ResendSig {
        file_id,
        expected_root,
      } => {
        let req_id = pull_state.alloc_need_id();
        ctx
          .send_frame(
            handle,
            ctrl_tx,
            &SyncFrame::GetSig {
              req_id,
              file_id,
              expected_root,
            },
          )
          .await?;
      }
      StalledRetry::SigExpired { file_id } => {
        pull_state.pending_sig_map.remove(&file_id);
        return Err(Error::Timeout);
      }
    }
  }
  Ok(())
}

async fn send_small_pack_need_batches(
  ctx: &mut TransferCtx,
  handle: &MpShardHandle,
  ctrl_tx: u32,
  pull_small_li: &[CatalogEntry],
  pull_state: &mut ClientPullState,
) -> Result<()> {
  let mut item_li = Vec::with_capacity(pull_small_li.len().min(PACK_NEED_BATCH_MAX));
  for small in pull_small_li {
    let file_id = ctx
      .remote_id_by_path(&small.lengthy.entry.path)
      .ok_or(Error::Protocol)?;
    pull_state
      .pending_small_pull_set
      .insert(small.lengthy.entry.path.clone());
    item_li.push((file_id, small.lengthy.entry.payload_digest));
    if item_li.len() >= PACK_NEED_BATCH_MAX {
      let req_id = pull_state.alloc_need_id();
      let batch = mem::replace(&mut item_li, Vec::with_capacity(PACK_NEED_BATCH_MAX));
      ctx
        .send_frame(
          handle,
          ctrl_tx,
          &SyncFrame::PackNeed {
            req_id,
            stream_class: StreamClass::Highspeed,
            item_li: batch,
          },
        )
        .await?;
    }
  }
  if !item_li.is_empty() {
    let req_id = pull_state.alloc_need_id();
    ctx
      .send_frame(
        handle,
        ctrl_tx,
        &SyncFrame::PackNeed {
          req_id,
          stream_class: StreamClass::Highspeed,
          item_li,
        },
      )
      .await?;
  }
  Ok(())
}

async fn handle_client_rx_compute(
  ctx: &mut TransferCtx,
  handle: &MpShardHandle,
  ctrl_tx: u32,
  plan: &SyncPlan,
  pull_state: &mut ClientPullState,
  out: ComputeOutput,
) -> Result<()> {
  let ComputeOutput::DecompressChunk {
    job_id,
    file_id,
    chunk_index,
    offset,
    raw_len,
    chunk_digest,
    result,
    ..
  } = out
  else {
    return Err(Error::Protocol);
  };
  pull_state.decompress_inflight.remove(&job_id);
  if ctx
    .finish_decompressed_chunk(file_id, chunk_index, offset, raw_len, chunk_digest, result)
    .await?
    .is_some()
  {
    pump_large_pulls(ctx, handle, ctrl_tx, plan, pull_state).await?;
  }
  Ok(())
}

async fn apply_pull_pack_batch(
  ctx: &mut TransferCtx,
  plan: &SyncPlan,
  pull_state: &mut ClientPullState,
  local_subspace: SubspaceId,
  comp_type: u8,
  payload: Bytes,
) -> Result<()> {
  let unpacked = ctx.unpack_pack_batch(comp_type, payload).await?;
  let mut write_li = Vec::with_capacity(unpacked.len());
  let mut commit_li = Vec::with_capacity(unpacked.len());
  for (meta, data) in unpacked {
    if !is_valid_sync_rel(&meta.rel_path) {
      return Err(Error::PathEscape);
    }
    if ctx.is_ignored_rel(&meta.rel_path) {
      continue;
    }
    let orig_path = WillowPath::parse(&meta.rel_path)?;
    TransferCtx::validate_pack_entry(
      &pull_state.pending_small_pull_set,
      &meta,
      ctx.remote_meta_map.get(&orig_path),
      &orig_path,
    )?;
    let write_rel = plan
      .conflict_remap
      .get(&orig_path)
      .cloned()
      .unwrap_or_else(|| meta.rel_path.clone());
    if !is_valid_sync_rel(&write_rel) {
      return Err(Error::PathEscape);
    }
    if ctx.is_ignored_rel(&write_rel) {
      pull_state.pending_small_pull_set.remove(&orig_path);
      continue;
    }
    let write_willow = WillowPath::parse(&write_rel)?;
    write_li.push((write_rel.clone(), data, random_nonce()?, meta.mtime_ns));
    commit_li.push((orig_path, write_willow, write_rel, meta));
  }
  async_write_atomic_batch(
    &ctx.root,
    write_li,
    &mut ctx.created_dir_set,
    &mut ctx.verified_dir_set,
  )
  .await?;
  for (orig_path, write_willow, write_rel, meta) in commit_li {
    pull_state.pending_small_pull_set.remove(&orig_path);
    ctx
      .record_packed_entry(&orig_path, write_willow, write_rel, &meta, local_subspace)
      .await?;
  }
  Ok(())
}

async fn flush_conflict_pushes(
  ctx: &mut TransferCtx,
  handle: &MpShardHandle,
  streams: ClientStreams,
  plan: &mut SyncPlan,
  mut meta_li: Vec<SyncEntryMeta>,
  mut small_li: Vec<CatalogEntry>,
  tx_sched: &mut TxScheduler,
) -> Result<()> {
  for (_orig, conflict_rel) in mem::take(&mut plan.conflict_extra_push) {
    let cw = WillowPath::parse(&conflict_rel)?;
    if let Some(entry) = ctx.catalog.get(&cw).cloned() {
      let file_id = ctx.alloc_local_file_id(&cw);
      queue_push_entry(
        file_id,
        entry,
        &mut meta_li,
        &mut small_li,
        &mut plan.push_large_map,
      );
    }
  }
  if !meta_li.is_empty() {
    ctx
      .send_manifest_batch_li(handle, streams.ctrl_tx, &meta_li, 1)
      .await?;
    for meta in &meta_li {
      let rel = meta.lengthy.entry.path.as_rel().to_owned();
      if !meta.tombstone {
        ctx.baseline.set(rel, meta.lengthy.entry.payload_digest);
      } else {
        ctx.baseline.remove(&rel);
      }
    }
  }
  if !small_li.is_empty() {
    tx_sched.enqueue_small_li(streams.high_tx, &small_li);
  }
  Ok(())
}

fn check_client_timeout<L: AsyncLink<SlabPage> + 'static>(
  conn: &QioMpConn<L>,
  min_backlog: &mut u64,
  last_progress: &mut Instant,
  io_wait: Duration,
) -> Result<()> {
  let st = conn.stats();
  let backlog = st.send_queue.saturating_add(st.inflight);
  if backlog.saturating_add(PROGRESS_STEP_BYTE) <= *min_backlog
    || (backlog == 0 && *min_backlog > 0)
  {
    *min_backlog = backlog;
    *last_progress = Instant::now();
    return Ok(());
  }
  if last_progress.elapsed() >= io_wait {
    return Err(Error::Timeout);
  }
  Ok(())
}

/// Runs full-duplex pulls and pushes concurrently over `conn`, holding back only
/// conflict-remapped local writes until their server pulls complete.
pub(crate) async fn execute_sync<L: AsyncLink<SlabPage> + 'static>(
  ctx: &mut TransferCtx,
  conn: &QioMpConn<L>,
  streams: ClientStreams,
  cfg: &SyncConfig,
  scope: &SyncScope,
  local_subspace: SubspaceId,
  plan: &mut SyncPlan,
) -> Result<(u64, u64, PayloadDigest)> {
  let handle = conn.handle();
  debug!(
    "client: plan pull_small={} pull_large={} push_meta={} push_small={} push_large={}",
    plan.pull_small_li.len(),
    plan.pull_large_li.len(),
    plan.push_meta_li.len(),
    plan.push_small_li.len(),
    plan.push_large_map.len()
  );

  let srtt = conn.srtt();
  let mut pull_state = ClientPullState::new(!srtt.is_zero() && srtt < SIG_FIRST_SRTT_MAX);
  send_small_pack_need_batches(
    ctx,
    handle,
    streams.ctrl_tx,
    &plan.pull_small_li,
    &mut pull_state,
  )
  .await?;
  pump_large_pulls(ctx, handle, streams.ctrl_tx, plan, &mut pull_state).await?;

  let mut immediate_meta_li = Vec::with_capacity(plan.push_meta_li.len());
  let mut deferred_meta_li = Vec::new();
  for meta in mem::take(&mut plan.push_meta_li) {
    if plan.conflict_remap.contains_key(&meta.lengthy.entry.path) {
      deferred_meta_li.push(meta);
    } else {
      immediate_meta_li.push(meta);
    }
  }
  let mut immediate_small_li = Vec::with_capacity(plan.push_small_li.len());
  let mut deferred_small_li = Vec::new();
  for entry in mem::take(&mut plan.push_small_li) {
    if plan.conflict_remap.contains_key(&entry.lengthy.entry.path) {
      deferred_small_li.push(entry);
    } else {
      immediate_small_li.push(entry);
    }
  }

  let mut tx_sched = TxScheduler::new();
  if !immediate_meta_li.is_empty() {
    ctx
      .send_manifest_batch_li(handle, streams.ctrl_tx, &immediate_meta_li, 1)
      .await?;
    for meta in &immediate_meta_li {
      let rel = meta.lengthy.entry.path.as_rel().to_owned();
      if !meta.tombstone {
        ctx.baseline.set(rel, meta.lengthy.entry.payload_digest);
      } else {
        ctx.baseline.remove(&rel);
      }
    }
  }
  if !immediate_small_li.is_empty() {
    tx_sched.enqueue_small_li(streams.high_tx, &immediate_small_li);
  }

  let eager_budget = MAX_EAGER_PUSH_BYTES as u64;
  let mut candidate_li: Vec<CatalogEntry> = plan
    .push_large_map
    .values()
    .filter(|entry| {
      !entry.chunk_li.is_empty() && !plan.conflict_remap.contains_key(&entry.lengthy.entry.path)
    })
    .cloned()
    .collect();
  candidate_li.sort_by(|a, b| a.lengthy.entry.path.cmp(&b.lengthy.entry.path));
  let mut eager_sent_map: HashMap<u32, Instant> = HashMap::new();
  let mut eager_bytes = 0u64;
  let mut eager_cnt = 0usize;
  for entry in candidate_li {
    if eager_cnt >= MAX_ACTIVE_LARGE_FILES {
      break;
    }
    let path = &entry.lengthy.entry.path;
    let has_remote_large = ctx.remote_meta_map.get(path).is_some_and(|item| {
      !item.tombstone && item.lengthy.entry.payload_len as usize > SMALL_FILE_MAX
    });
    if has_remote_large {
      continue;
    }
    let sz = entry.lengthy.entry.payload_len;
    if eager_bytes.saturating_add(sz) <= eager_budget {
      eager_bytes = eager_bytes.saturating_add(sz);
      eager_cnt += 1;
      let file_id = ctx.alloc_local_file_id(path);
      eager_sent_map.insert(file_id, Instant::now());
      let index_li = all_chunk_index_li(&entry);
      tx_sched.enqueue_on_stream(streams.high_tx, 0, file_id, entry, index_li);
    }
  }

  let io_wait = transfer_io_timeout(cfg);
  let wait_slice = io_wait.min(CLIENT_WAIT_SLICE);
  let mut last_progress = Instant::now();
  let mut min_backlog = u64::MAX;
  let mut conflict_flushed = false;
  let mut done_sent = false;
  let mut done_ack = false;
  let mut summary_totals = (0u64, 0u64, PayloadDigest::ZERO);

  loop {
    ctx.sync_net_speed(conn);
    tx_sched.pump_submit(ctx, handle, conn.stats()).await?;
    while let Some(out) = ctx.pool.try_recv() {
      last_progress = Instant::now();
      min_backlog = u64::MAX;
      if let Some(unhandled) = tx_sched.finish_output(ctx, conn, out).await? {
        handle_client_rx_compute(
          ctx,
          handle,
          streams.ctrl_tx,
          plan,
          &mut pull_state,
          unhandled,
        )
        .await?;
      }
    }
    retry_stalled_pulls(ctx, handle, streams.ctrl_tx, conn, &mut pull_state).await?;

    if !conflict_flushed && pull_state.is_done(ctx, plan) {
      ctx.remote_meta_map.clear();
      flush_conflict_pushes(
        ctx,
        handle,
        streams,
        plan,
        mem::take(&mut deferred_meta_li),
        mem::take(&mut deferred_small_li),
        &mut tx_sched,
      )
      .await?;
      conflict_flushed = true;
    }
    if conflict_flushed && !done_sent && !tx_sched.has_pending() {
      let (file_cnt, logical_byte_cnt) = ctx.catalog.logical_total(&scope.area.path_prefix);
      let root_digest = ctx.catalog.directory_root_digest(&scope.area.path_prefix);
      summary_totals = (file_cnt, logical_byte_cnt, root_digest);
      debug!("client: sending Done, waiting Done ack");
      ctx
        .send_frame(
          handle,
          streams.ctrl_tx,
          &SyncFrame::Done {
            epoch: 1,
            root_digest,
            logical_byte_cnt,
            file_cnt,
          },
        )
        .await?;
      done_sent = true;
    }
    if done_sent && done_ack && !tx_sched.has_pending() {
      break;
    }

    let mut frame_li = ctx.try_recv_frame_batch(handle)?;
    if frame_li.is_empty() {
      if tx_sched.has_submittable() {
        continue;
      }
      if tx_sched.has_inflight() || !pull_state.decompress_inflight.is_empty() {
        match wait_client_wire_or_compute(ctx, handle, wait_slice).await? {
          ClientWaitOutcome::Frames(li) => {
            last_progress = Instant::now();
            frame_li = li;
          }
          ClientWaitOutcome::Compute(out) => {
            last_progress = Instant::now();
            min_backlog = u64::MAX;
            if let Some(unhandled) = tx_sched.finish_output(ctx, conn, out).await? {
              handle_client_rx_compute(
                ctx,
                handle,
                streams.ctrl_tx,
                plan,
                &mut pull_state,
                unhandled,
              )
              .await?;
            }
            continue;
          }
          ClientWaitOutcome::SliceTimeout => {
            check_client_timeout(conn, &mut min_backlog, &mut last_progress, io_wait)?;
            continue;
          }
          ClientWaitOutcome::Eof => return Err(Error::UnexpectedEof),
        }
      } else {
        match ctx.recv_frame_batch(handle, wait_slice).await {
          Ok(li) => {
            last_progress = Instant::now();
            frame_li = li;
          }
          Err(Error::Timeout) => {
            check_client_timeout(conn, &mut min_backlog, &mut last_progress, io_wait)?;
            continue;
          }
          Err(err) => return Err(err),
        }
      }
    } else {
      last_progress = Instant::now();
    }

    let mut idx = 0usize;
    while idx < frame_li.len() {
      let (_, frame) = mem::replace(
        &mut frame_li[idx],
        (
          0,
          SyncFrame::ErrorMsg {
            code: 0,
            message: String::new(),
          },
        ),
      );
      idx += 1;
      match frame {
        SyncFrame::PackBatchFrame {
          comp_type, payload, ..
        } => {
          apply_pull_pack_batch(
            ctx,
            plan,
            &mut pull_state,
            local_subspace,
            comp_type,
            payload,
          )
          .await?;
        }
        SyncFrame::ChunkSig {
          file_id,
          root_digest,
          chunk_avg_len,
          comp_type,
          payload,
          ..
        } => {
          if ctx
            .complete_pending_sig(
              handle,
              streams.ctrl_tx,
              InboundChunkSig {
                file_id,
                root_digest,
                chunk_avg_len,
                comp_type,
                payload,
              },
              &mut pull_state.pending_sig_map,
              &mut pull_state.decompress_inflight,
            )
            .await?
            .is_some()
          {
            pump_large_pulls(ctx, handle, streams.ctrl_tx, plan, &mut pull_state).await?;
          }
        }
        SyncFrame::DataFrame {
          file_id,
          chunk_index,
          offset,
          raw_len,
          chunk_digest,
          comp_type,
          payload,
          ..
        } => {
          if let Some(job_id) = ctx
            .submit_inbound_data_frame(
              file_id,
              EarlyDataFrame {
                chunk_index,
                offset,
                raw_len,
                chunk_digest,
                comp_type,
                payload,
              },
            )
            .await?
          {
            pull_state.decompress_inflight.insert(job_id);
            if pull_state.decompress_inflight.len() >= MAX_RX_PIPELINE {
              let done_li = ctx
                .drain_decompress_jobs(&mut pull_state.decompress_inflight, MAX_RX_PIPELINE / 2)
                .await?;
              if !done_li.is_empty() {
                pump_large_pulls(ctx, handle, streams.ctrl_tx, plan, &mut pull_state).await?;
              }
            }
          }
        }
        SyncFrame::GetSig {
          req_id,
          file_id,
          expected_root,
        } => {
          let Some(path) = ctx.local_path_by_id(file_id).cloned() else {
            continue;
          };
          let Some(entry) = plan.push_large_map.get(&path) else {
            continue;
          };
          if entry.lengthy.entry.payload_digest == expected_root {
            ctx
              .send_chunk_sig(handle, streams.ctrl_tx, req_id, file_id, entry)
              .await?;
            min_backlog = u64::MAX;
            last_progress = Instant::now();
          }
        }
        SyncFrame::ChunkNeed {
          req_id,
          file_id,
          retry,
          selection,
          ..
        } => {
          let Some(path) = ctx.local_path_by_id(file_id).cloned() else {
            continue;
          };
          let Some(entry) = plan.push_large_map.get(&path) else {
            continue;
          };
          let suppress_window = conn.srtt().saturating_mul(2).max(EAGER_SUPPRESS_MIN);
          if !retry
            && eager_sent_map
              .get(&file_id)
              .is_some_and(|sent_at| sent_at.elapsed() < suppress_window)
          {
            continue;
          }
          eager_sent_map.remove(&file_id);
          let Some(index_li) = selection_index_li(entry, &selection) else {
            continue;
          };
          tx_sched.enqueue_on_stream(streams.high_tx, req_id, file_id, entry.clone(), index_li);
          min_backlog = u64::MAX;
          last_progress = Instant::now();
        }
        SyncFrame::Done { .. } => {
          done_ack = true;
        }
        SyncFrame::ErrorMsg { code, message } => {
          return Err(map_remote_error(code, message));
        }
        _ => {}
      }
      if idx == frame_li.len() && pull_state.decompress_inflight.len() < MAX_RX_PIPELINE {
        let extra = ctx.try_recv_frame_batch(handle)?;
        if !extra.is_empty() {
          frame_li.extend(extra);
        }
      }
    }
  }

  Ok(summary_totals)
}

pub(crate) async fn decompress_manifest(
  pool: &mut ComputePool,
  comp_type: u8,
  payload: Bytes,
) -> Result<Vec<SyncEntryMeta>> {
  let job_id = pool.next_id();
  pool
    .submit(ComputeTask::DecompressBlob {
      job_id,
      tag: 0,
      comp_type,
      payload,
      max_len: DECODE_LIMIT_MAX,
    })
    .await?;
  let ComputeOutput::DecompressBlob { result, .. } = pool.recv_job(job_id).await? else {
    return Err(Error::Protocol);
  };
  let raw = result?;
  decode_manifest_list(&raw)
}

/// Expands every chunk index of `entry` in ascending order.
fn all_chunk_index_li(entry: &CatalogEntry) -> Vec<u32> {
  let cnt = u32::try_from(entry.chunk_li.len()).unwrap_or(u32::MAX);
  (0..cnt).collect()
}

/// Expands a peer `ChunkNeed` selection.
///
/// `FullFile` maps to every chunk, while an explicitly empty `IndexList` or a
/// zero bitmask returns `None`: an empty selection must never degrade into a
/// whole-file retransmit. The server applies the same rule in `handle_pack_need`.
fn selection_index_li(entry: &CatalogEntry, selection: &ChunkSelection) -> Option<Vec<u32>> {
  if selection.is_full_file() {
    let index_li = all_chunk_index_li(entry);
    return (!index_li.is_empty()).then_some(index_li);
  }
  let index_li = selection.to_index_li();
  (!index_li.is_empty()).then_some(index_li)
}

pub(crate) fn map_remote_error(code: u16, message: String) -> Error {
  if code == 403 && message.contains("seeding") {
    Error::SeedDenied
  } else if code == 403 {
    Error::Permission(message)
  } else if code == 404 {
    Error::NotFound(message)
  } else if code == 409 {
    Error::PackNeedStale(message)
  } else {
    Error::Protocol
  }
}

#[cfg(test)]
mod tests {
  use bytes::Bytes;

  use super::selection_index_li;
  use crate::{
    catalog::CatalogEntry,
    chunk::ChunkMeta,
    model::{Entry, Path as WillowPath, PayloadDigest, SubspaceId, Timestamp},
    proto::ChunkSelection,
  };

  fn entry(chunk_cnt: usize) -> CatalogEntry {
    let len = (chunk_cnt * 10) as u64;
    let chunk_li: Vec<ChunkMeta> = (0..chunk_cnt)
      .map(|_| ChunkMeta {
        len: 10,
        digest: [0u8; 16],
      })
      .collect();
    CatalogEntry::live(
      Entry::new(
        SubspaceId::MIN,
        WillowPath::parse("a.bin").expect("valid path"),
        Timestamp::new(0),
        len,
        PayloadDigest::ZERO,
      ),
      len,
      chunk_li,
    )
  }

  #[test]
  fn empty_index_list_requests_nothing() {
    let entry = entry(3);
    assert!(selection_index_li(&entry, &ChunkSelection::IndexList(Vec::new())).is_none());
  }

  #[test]
  fn zero_bitmask_requests_nothing() {
    let entry = entry(3);
    let selection = ChunkSelection::Bitmask {
      total_chunk_cnt: 3,
      mask: Bytes::from_static(&[0]),
    };
    assert!(selection_index_li(&entry, &selection).is_none());
  }

  #[test]
  fn full_file_requests_every_chunk() {
    let e = entry(3);
    assert_eq!(
      selection_index_li(&e, &ChunkSelection::FullFile),
      Some(vec![0, 1, 2])
    );
    assert!(selection_index_li(&entry(0), &ChunkSelection::FullFile).is_none());
  }
}
