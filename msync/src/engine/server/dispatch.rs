//! Server inbound frame dispatch.

use super::*;
use crate::auth::AuthSession;

/// Borrowed session state needed while dispatching one batch of frames.
pub(super) struct DispatchArgs<'a, L: AsyncLink<SlabPage> + 'static, A: SyncAuth + 'static> {
  pub ctx: &'a mut TransferCtx,
  pub conn: &'a HioMpConn<L>,
  pub cfg: &'a SyncConfig,
  pub handle: &'a MpShardHandle,
  pub ctrl_tx: u32,
  pub auth: &'a A,
  pub session: &'a AuthSession,
  pub peer: &'a ServerPeer<'a, L, A>,
  pub tx_sched: &'a mut TxScheduler,
  pub state: &'a mut ServerRxState,
  pub scope: &'a mut SyncScope,
  pub frame_li: &'a mut Vec<(u32, SyncFrame)>,
  pub small_need_li: &'a mut Vec<(StreamClass, CatalogEntry)>,
  pub progress: &'a mut Option<ProgressHandle>,
}

/// Applies every buffered inbound frame to the session state.
pub(super) async fn dispatch_frames<L: AsyncLink<SlabPage> + 'static, A: SyncAuth + 'static>(
  args: DispatchArgs<'_, L, A>,
) -> Result<()> {
  let DispatchArgs {
    ctx,
    conn,
    cfg,
    handle,
    ctrl_tx,
    auth,
    session,
    peer,
    tx_sched,
    state,
    scope,
    frame_li,
    small_need_li,
    progress,
  } = args;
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
          *scope = SyncScope::for_prefix(area.path_prefix.clone(), None);
        }
      }
      SyncFrame::RbsrRangeReq {
        req_id,
        slice,
        summary,
      } => {
        handle_rbsr_req(ctx, peer, req_id, &slice, summary).await?;
      }
      SyncFrame::GetSig {
        req_id,
        file_id,
        expected_root,
      } => {
        state.dirty = true;
        run_opt_stall(
          progress.as_ref(),
          handle_get_sig(ctx, peer, cfg.seed_policy, req_id, file_id, expected_root),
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
            ctx,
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
          *progress = Some(ProgressHandle::spawn(
            conn,
            Rc::clone(&ctx.logical_progress),
            0,
            cfg.progress,
            cfg.stall_timeout,
          ));
        }
        let stale_li = run_opt_stall(
          progress.as_ref(),
          handle_pack_need(
            ctx,
            peer,
            cfg.seed_policy,
            stream_class,
            item_li,
            small_need_li,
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
          *progress = Some(ProgressHandle::spawn(
            conn,
            Rc::clone(&ctx.logical_progress),
            0,
            cfg.progress,
            cfg.stall_timeout,
          ));
        }
        let queued_small = run_opt_stall(
          progress.as_ref(),
          handle_chunk_need(
            ctx,
            peer,
            cfg.seed_policy,
            tx_sched,
            small_need_li,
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
          ctx,
          peer,
          meta_li,
          &mut state.pending_small_push_set,
          &mut state.queued_large_push,
        )
        .await?;
        pump_queued_large_pushes(
          ctx,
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
          || state.deferred_pack_byte_cnt.saturating_add(payload.len()) > MAX_DEFERRED_PACK_BYTE_CNT
        {
          return Err(Error::Protocol);
        }
        state.dirty = true;
        let entry_li = ctx.unpack_pack_batch(comp_type, payload).await?;
        match ctx
          .apply_unpacked_pack_batch(
            &entry_li,
            session.peer_subspace,
            Some((auth, session)),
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
              || state.deferred_pack_byte_cnt.saturating_add(byte_cnt) > MAX_DEFERRED_PACK_BYTE_CNT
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
                ctx,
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
        if !auth.can_write(session, &meta.path) {
          return Err(Error::Permission(meta.path.to_string()));
        }
        state.dirty = true;
        apply_tombstone(ctx, meta.subspace, meta.path, meta.timestamp).await?;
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
          if auth.can_write(session, &tm.path) {
            apply_tombstone(ctx, tm.subspace, tm.path, tm.timestamp).await?;
          }
        }
        if !upsert_li.is_empty() {
          apply_manifest_entry_li(
            ctx,
            peer,
            upsert_li,
            &mut state.pending_small_push_set,
            &mut state.queued_large_push,
          )
          .await?;
          pump_queued_large_pushes(
            ctx,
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
  Ok(())
}
