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
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use log::debug;
use manifest::{apply_manifest_entry_li, apply_tombstone, pump_queued_large_pushes};
use mpath_core::StreamClass;
use mpath_link::AsyncLink;
use mpath_qio::{MpShardHandle, QioMpConn, SlabPage};
use qio::{Either, select, time::timeout};

use crate::{
  Error, Result,
  auth::SyncAuth,
  catalog::CatalogEntry,
  chunk::empty_chunk_li,
  engine::{
    SyncConfig, SyncStats,
    client::{decompress_manifest, transfer_io_timeout},
    common::{
      EarlyDataFrame, InboundChunkSig, MAX_RX_PIPELINE, PackApply, PendingSig, ProgressHandle,
      StalledRetry, TransferCtx, TxScheduler, run_opt_stall,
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
    Either::Left(Ok(Some(chunk))) => {
      ctx.counter.record_wire_rx(chunk.data.len());
      let mut out: Vec<(u32, SyncFrame)> = ctx
        .mux
        .push_bytes(chunk.stream, chunk.data)?
        .into_iter()
        .map(|f| (chunk.stream, f))
        .collect();
      out.extend(ctx.try_recv_frame_batch(handle)?);
      Ok(ServerWaitOutcome::Frames(out))
    }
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
    Ok(Some(chunk)) => {
      ctx.counter.record_wire_rx(chunk.data.len());
      let mut out: Vec<(u32, SyncFrame)> = ctx
        .mux
        .push_bytes(chunk.stream, chunk.data)?
        .into_iter()
        .map(|f| (chunk.stream, f))
        .collect();
      out.extend(ctx.try_recv_frame_batch(handle)?);
      Ok(ServerWaitOutcome::Frames(out))
    }
    Ok(None) => Ok(ServerWaitOutcome::Eof),
    Err(_) => Ok(ServerWaitOutcome::SliceTimeout),
  }
}

async fn handle_server_compute<L: AsyncLink<SlabPage> + 'static>(
  ctx: &mut TransferCtx,
  conn: &QioMpConn<L>,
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
  conn: &QioMpConn<L>,
  ctrl_tx: u32,
  pending_sig_map: &mut HashMap<u32, PendingSig>,
) -> Result<()> {
  let retry_li = ctx.stalled_retry_li(conn.srtt(), pending_sig_map);
  let handle = conn.handle();
  for action in retry_li {
    match action {
      StalledRetry::ChunkNeed {
        file_id,
        expected_root,
        selection,
      } => {
        let req_id = ctx.alloc_req_id();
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
        pending_sig_map.insert(file_id, PendingSig::new(remote, StreamClass::Highspeed));
        let req_id = ctx.alloc_req_id();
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
        let req_id = ctx.alloc_req_id();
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
        pending_sig_map.remove(&file_id);
        return Err(Error::Timeout);
      }
    }
  }
  Ok(())
}

/// Runs one authenticated server-side sync session over an established or
/// listening `QioMpConn`.
pub async fn run_server_conn<L: AsyncLink<SlabPage> + 'static, A: SyncAuth + 'static>(
  conn: QioMpConn<L>,
  cfg: SyncConfig,
  auth: A,
) -> Result<SyncStats> {
  let started = Instant::now();
  let pool = ComputePool::with_policy(
    cfg.pin_cpu,
    cfg.worker_cnt,
    cfg.compression_level,
    cfg.compress_disabled,
  )?;
  let mut ctx = TransferCtx::init(cfg.root.clone(), pool, cfg.upload_limit_kbps).await?;
  // Reuse the whole-tree catalog checkpoint only for an unscoped scan.
  ctx.adopt_warm_catalog(cfg.subdir.is_none());

  conn.wait_established(cfg.io_timeout).await?;
  let handle = conn.handle();
  handle.switch_cc(cfg.cc_mode).await?;

  let ctrl_tx = handle.open_stream(StreamClass::Control, true).await?;
  let high_tx = handle.open_stream(StreamClass::Highspeed, false).await?;
  let smooth_tx = handle.open_stream(StreamClass::Smooth, false).await?;

  let ignore_cfg = IgnoreConfig {
    respect_gitignore: cfg.respect_gitignore,
    ignore_file: cfg.ignore_file.clone(),
    ignore_rule_li: cfg.ignore_rule_li.clone(),
  };
  let local_subspace = auth.local_subspace();

  let scan_job = ctx
    .start_scan_local_tree(ignore_cfg, cfg.subdir.clone(), local_subspace)
    .await?;

  let (session, mut scope) =
    server_handshake(&mut ctx, handle, ctrl_tx, &cfg, &auth, local_subspace).await?;

  let (indexed_li, ignore_filter) = ctx.finish_scan_local_tree(scan_job).await?;
  let collect_seen = cfg.delete;
  let mut seen_rel = if collect_seen {
    HashSet::with_capacity(indexed_li.len())
  } else {
    HashSet::new()
  };
  let mut entry_li = Vec::with_capacity(indexed_li.len());
  for item in indexed_li {
    if collect_seen {
      seen_rel.insert(item.rel_path);
    }
    entry_li.push(item.entry);
  }
  ctx.merge_scanned_catalog(entry_li);
  if collect_seen {
    ctx.run_baseline_delete(
      &ignore_filter,
      cfg.subdir.as_ref(),
      &seen_rel,
      local_subspace,
    );
  }

  let mut state = ServerRxState::new();
  let mut tx_sched = TxScheduler::new();
  let mut ports_used = 1usize;
  let peer = ServerPeer {
    conn: &conn,
    ctrl_tx,
    auth: &auth,
    session: &session,
  };
  let mut progress: Option<ProgressHandle> = None;
  let telemetry = conn.telemetry();
  let mut last_wire_bytes = telemetry.total_byte();
  let mut last_wire_active = Instant::now();
  let mut eof_closed = false;

  'session: loop {
    ctx.sync_net_speed(&conn);
    ports_used = ports_used.max(super::active_port_cnt(&conn));

    run_opt_stall(
      progress.as_ref(),
      tx_sched.pump_submit(&mut ctx, handle, conn.stats()),
    )
    .await?;
    while let Some(out) = ctx.pool.try_recv() {
      last_wire_active = Instant::now();
      run_opt_stall(
        progress.as_ref(),
        handle_server_compute(&mut ctx, &conn, ctrl_tx, &mut tx_sched, &mut state, out),
      )
      .await?;
    }
    if state.is_complete(&ctx, &tx_sched) {
      break 'session;
    }

    run_opt_stall(
      progress.as_ref(),
      retry_stalled_active_dl(&mut ctx, &conn, ctrl_tx, &mut state.pending_sig_map),
    )
    .await?;

    let mut frame_li = ctx.try_recv_frame_batch(handle)?;
    if frame_li.is_empty() {
      if tx_sched.has_submittable() {
        continue 'session;
      }
      let wait_to = if progress.is_some() {
        transfer_io_timeout(&cfg)
      } else {
        cfg.io_timeout
      };
      let wait_slice = if !ctx.active_dl_map.is_empty() {
        wait_to.min(SERVER_RETRY_SLICE)
      } else {
        wait_to.min(SERVER_WAIT_SLICE)
      };
      let outcome = if tx_sched.has_inflight() || !state.decompress_inflight.is_empty() {
        run_opt_stall(
          progress.as_ref(),
          wait_wire_or_compute(&mut ctx, handle, wait_slice),
        )
        .await?
      } else {
        run_opt_stall(
          progress.as_ref(),
          wait_wire_only(&mut ctx, handle, wait_slice),
        )
        .await?
      };
      match outcome {
        ServerWaitOutcome::Frames(li) => {
          last_wire_bytes = telemetry.total_byte();
          last_wire_active = Instant::now();
          frame_li = li;
        }
        ServerWaitOutcome::Compute(out) => {
          last_wire_active = Instant::now();
          run_opt_stall(
            progress.as_ref(),
            handle_server_compute(&mut ctx, &conn, ctrl_tx, &mut tx_sched, &mut state, out),
          )
          .await?;
          continue 'session;
        }
        ServerWaitOutcome::SliceTimeout => {
          let cur_bytes = telemetry.total_byte();
          if cur_bytes > last_wire_bytes {
            last_wire_bytes = cur_bytes;
            last_wire_active = Instant::now();
          } else if last_wire_active.elapsed() >= wait_to {
            return Err(Error::Timeout);
          }
          continue 'session;
        }
        ServerWaitOutcome::Eof => {
          eof_closed = true;
          break 'session;
        }
      }
    } else {
      last_wire_bytes = telemetry.total_byte();
      last_wire_active = Instant::now();
    }

    let mut small_need_li: Vec<(StreamClass, CatalogEntry)> = Vec::new();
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
        SyncFrame::Subscribe { area, .. } => {
          if scope.area.path_prefix.is_prefix_of(&area.path_prefix) {
            scope = SyncScope::for_prefix(area.path_prefix.clone(), None);
          }
        }
        SyncFrame::RbsrRangeReq {
          req_id,
          slice,
          summary,
        } => {
          handle_rbsr_req(&mut ctx, &peer, req_id, &slice, summary).await?;
        }
        SyncFrame::GetSig {
          req_id,
          file_id,
          expected_root,
        } => {
          state.dirty = true;
          run_opt_stall(
            progress.as_ref(),
            handle_get_sig(
              &mut ctx,
              &peer,
              cfg.seed_policy,
              req_id,
              file_id,
              expected_root,
            ),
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
          state.dirty = true;
          let finished = ctx
            .complete_pending_sig(
              handle,
              ctrl_tx,
              InboundChunkSig {
                file_id,
                root_digest,
                chunk_avg_len,
                comp_type,
                payload,
              },
              &mut state.pending_sig_map,
              &mut state.decompress_inflight,
            )
            .await?;
          if finished.is_some() {
            pump_queued_large_pushes(
              &mut ctx,
              handle,
              ctrl_tx,
              &mut state.queued_large_push,
              &mut state.pending_sig_map,
              &mut state.decompress_inflight,
            )
            .await?;
          }
        }
        SyncFrame::PackNeed {
          stream_class,
          item_li,
          ..
        } => {
          state.dirty = true;
          if progress.is_none() && (cfg.progress || !cfg.stall_timeout.is_zero()) {
            progress = Some(ProgressHandle::spawn(
              &conn,
              Rc::clone(&ctx.logical_progress),
              0,
              cfg.progress,
              cfg.stall_timeout,
            ));
          }
          let stale_li = run_opt_stall(
            progress.as_ref(),
            handle_pack_need(
              &mut ctx,
              &peer,
              cfg.seed_policy,
              stream_class,
              item_li,
              &mut small_need_li,
            ),
          )
          .await?;
          for stale in stale_li {
            ctx
              .send_frame(
                handle,
                ctrl_tx,
                &SyncFrame::ErrorMsg {
                  code: 409,
                  message: format!(
                    "pack need entry is no longer small: {} ({} bytes, file_id {})",
                    stale.path, stale.payload_len, stale.file_id
                  ),
                },
              )
              .await?;
          }
        }
        SyncFrame::ChunkNeed {
          req_id,
          file_id,
          expected_root,
          stream_class,
          selection,
          ..
        } => {
          state.dirty = true;
          if progress.is_none() && (cfg.progress || !cfg.stall_timeout.is_zero()) {
            progress = Some(ProgressHandle::spawn(
              &conn,
              Rc::clone(&ctx.logical_progress),
              0,
              cfg.progress,
              cfg.stall_timeout,
            ));
          }
          let queued_small = run_opt_stall(
            progress.as_ref(),
            handle_chunk_need(
              &mut ctx,
              &peer,
              cfg.seed_policy,
              &mut tx_sched,
              &mut small_need_li,
              ChunkNeedReq {
                req_id,
                file_id,
                expected_root,
                stream_class,
                selection,
              },
            ),
          )
          .await?;
          if queued_small
            && idx >= frame_li.len()
            && small_need_li.len() < 512
            && !tx_sched.has_pending()
            && state.decompress_inflight.is_empty()
          {
            if let Ok(Some(extra)) = timeout(Duration::from_millis(2), handle.recv()).await {
              ctx.counter.record_wire_rx(extra.data.len());
              for f in ctx.mux.push_bytes(extra.stream, extra.data)? {
                frame_li.push((extra.stream, f));
              }
            }
            for extra in ctx.try_recv_frame_batch(handle)? {
              frame_li.push(extra);
            }
          }
        }
        SyncFrame::TransferCc {
          req_id,
          stream_class,
        } => {
          tx_sched.set_req_class(handle, req_id, stream_class).await?;
        }
        SyncFrame::ManifestBatch {
          comp_type, payload, ..
        } => {
          state.dirty = true;
          ctx.counter.record_codec(comp_type, payload.len());
          let meta_li = decompress_manifest(&mut ctx.pool, comp_type, payload).await?;
          apply_manifest_entry_li(
            &mut ctx,
            &peer,
            meta_li,
            &mut state.pending_small_push_set,
            &mut state.queued_large_push,
          )
          .await?;
          pump_queued_large_pushes(
            &mut ctx,
            handle,
            ctrl_tx,
            &mut state.queued_large_push,
            &mut state.pending_sig_map,
            &mut state.decompress_inflight,
          )
          .await?;
        }
        SyncFrame::PackBatchFrame {
          comp_type, payload, ..
        } => {
          if !session.can_write {
            return Err(Error::Permission("write denied".to_owned()));
          }
          if state.deferred_pack_li.len() >= MAX_DEFERRED_PACK_CNT
            || state.deferred_pack_byte_cnt.saturating_add(payload.len())
              > MAX_DEFERRED_PACK_BYTE_CNT
          {
            return Err(Error::Protocol);
          }
          state.dirty = true;
          let entry_li = ctx.unpack_pack_batch(comp_type, payload).await?;
          match ctx
            .apply_unpacked_pack_batch(
              &entry_li,
              session.peer_subspace,
              Some((&auth, &session)),
              &state.pending_small_push_set,
              true,
              true,
            )
            .await?
          {
            PackApply::Applied(applied_li) => {
              for path in applied_li {
                state.pending_small_push_set.remove(&path);
              }
            }
            PackApply::PendingManifest => {
              let byte_cnt: usize = entry_li.iter().map(|(_, data)| data.len()).sum();
              if state.deferred_pack_li.len() >= MAX_DEFERRED_PACK_CNT
                || state.deferred_pack_byte_cnt.saturating_add(byte_cnt)
                  > MAX_DEFERRED_PACK_BYTE_CNT
              {
                return Err(Error::Protocol);
              }
              state.deferred_pack_byte_cnt += byte_cnt;
              state
                .deferred_pack_li
                .push(DeferredPack { entry_li, byte_cnt });
            }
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
          state.dirty = true;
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
            state.decompress_inflight.insert(job_id);
            if state.decompress_inflight.len() >= MAX_RX_PIPELINE {
              let done_li = ctx
                .drain_decompress_jobs(&mut state.decompress_inflight, MAX_RX_PIPELINE / 2)
                .await?;
              if !done_li.is_empty() {
                pump_queued_large_pushes(
                  &mut ctx,
                  handle,
                  ctrl_tx,
                  &mut state.queued_large_push,
                  &mut state.pending_sig_map,
                  &mut state.decompress_inflight,
                )
                .await?;
              }
            }
          }
        }
        SyncFrame::Tombstone(meta) => {
          if !auth.can_write(&session, &meta.path) {
            return Err(Error::Permission(meta.path.to_string()));
          }
          state.dirty = true;
          apply_tombstone(&mut ctx, meta.subspace, meta.path, meta.timestamp).await?;
        }
        SyncFrame::NotifyDelta {
          upsert_li,
          tombstone_li,
          ..
        } => {
          if !tombstone_li.is_empty() || !upsert_li.is_empty() {
            state.dirty = true;
          }
          for tm in tombstone_li {
            if auth.can_write(&session, &tm.path) {
              apply_tombstone(&mut ctx, tm.subspace, tm.path, tm.timestamp).await?;
            }
          }
          if !upsert_li.is_empty() {
            apply_manifest_entry_li(
              &mut ctx,
              &peer,
              upsert_li,
              &mut state.pending_small_push_set,
              &mut state.queued_large_push,
            )
            .await?;
            pump_queued_large_pushes(
              &mut ctx,
              handle,
              ctrl_tx,
              &mut state.queued_large_push,
              &mut state.pending_sig_map,
              &mut state.decompress_inflight,
            )
            .await?;
          }
        }
        SyncFrame::Done { .. } => {
          debug!("server: received Done");
          state.done_received = true;
        }
        _ => {}
      }
      if idx == frame_li.len()
        && !state.decompress_inflight.is_empty()
        && state.decompress_inflight.len() < MAX_RX_PIPELINE
      {
        let extra = ctx.try_recv_frame_batch(handle)?;
        if !extra.is_empty() {
          frame_li.extend(extra);
        }
      }
    }

    if !state.deferred_pack_li.is_empty() {
      let mut retry_li = Vec::with_capacity(state.deferred_pack_li.len());
      let mut next_byte_cnt = 0usize;
      for pack in mem::take(&mut state.deferred_pack_li) {
        match ctx
          .apply_unpacked_pack_batch(
            &pack.entry_li,
            session.peer_subspace,
            Some((&auth, &session)),
            &state.pending_small_push_set,
            true,
            true,
          )
          .await?
        {
          PackApply::Applied(applied_li) => {
            for path in applied_li {
              state.pending_small_push_set.remove(&path);
            }
          }
          PackApply::PendingManifest => {
            next_byte_cnt += pack.byte_cnt;
            retry_li.push(pack);
          }
        }
      }
      state.deferred_pack_li = retry_li;
      state.deferred_pack_byte_cnt = next_byte_cnt;
      if state.done_received && !state.deferred_pack_li.is_empty() {
        return Err(Error::Protocol);
      }
    }

    if !small_need_li.is_empty() {
      queue_small_need(&mut tx_sched, high_tx, smooth_tx, small_need_li);
    }

    if state.dirty && progress.is_none() && (cfg.progress || !cfg.stall_timeout.is_zero()) {
      progress = Some(ProgressHandle::spawn(
        &conn,
        Rc::clone(&ctx.logical_progress),
        0,
        cfg.progress,
        cfg.stall_timeout,
      ));
    }

    if state.is_complete(&ctx, &tx_sched) {
      break 'session;
    }
  }

  if let Some(prog) = progress.take() {
    prog.finish().await;
  }

  let (total_files, logical_bytes) = ctx.catalog.logical_total(&scope.area.path_prefix);
  let root_digest = ctx.catalog.directory_root_digest(&scope.area.path_prefix);

  if !eof_closed && state.is_complete(&ctx, &tx_sched) {
    for entry in ctx.catalog.iter_prefix(&scope.area.path_prefix) {
      if entry.tombstone {
        state.dirty = true;
        ctx.baseline.remove(entry.lengthy.entry.path.as_rel());
      }
    }
    if !cfg.dry_run {
      if state.dirty {
        ctx.finish_local_state().await?;
      } else {
        ctx.mark_clean_shutdown()?;
      }
    }
    ctx
      .send_frame(
        handle,
        ctrl_tx,
        &SyncFrame::Done {
          epoch: 1,
          root_digest,
          logical_byte_cnt: logical_bytes,
          file_cnt: total_files,
        },
      )
      .await?;
    // Wait for client to receive Done and close, avoiding premature local close.
    ports_used = ports_used.max(super::active_port_cnt(&conn));
    let close_wait = cfg.io_timeout.min(Duration::from_secs(10));
    loop {
      match ctx.recv_frame_batch(handle, close_wait).await {
        Ok(_) => {}
        Err(Error::UnexpectedEof | Error::Timeout) => break,
        Err(err) => return Err(err),
      }
    }
  }

  let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
  let mp_stat = conn.stats();
  ports_used = ports_used.max(super::active_port_cnt(&conn));
  let secs = (elapsed_ms as f64 / 1000.0).max(0.001);
  let throughput_mbps = (ctx.counter.wire_byte_cnt as f64 * 8.0) / (secs * 1_000_000.0);

  let _ = handle.close().await;
  ctx.pool.shutdown();

  Ok(SyncStats {
    elapsed_ms,
    total_files,
    logical_bytes,
    wire_bytes: ctx.counter.wire_byte_cnt,
    compressed_bytes: ctx.counter.compressed_byte_cnt,
    reused_bytes: ctx.counter.reused_byte_cnt,
    throughput_mbps,
    cc_mode: cfg.cc_mode,
    ports_used,
    loss_retransmits: mp_stat.retransmit_pkt_cnt,
    loss_ppm: mp_stat.loss_ppm,
    root_digest,
    pack_frame_cnt: ctx.counter.pack_frame_cnt,
    data_frame_cnt: ctx.counter.data_frame_cnt,
    raw_frame_cnt: ctx.counter.raw_frame_cnt,
    zstd_frame_cnt: ctx.counter.zstd_frame_cnt,
    conflict_cnt: ctx.counter.conflict_cnt,
    dry_run: cfg.dry_run,
    planned_push_li: Vec::new(),
    planned_pull_li: Vec::new(),
    planned_delete_li: Vec::new(),
  })
}
