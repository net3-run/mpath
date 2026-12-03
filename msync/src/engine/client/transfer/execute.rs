//! Client sync execution loop and manifest decompression.

use super::{
  pull::{
    apply_pull_pack_batch, flush_conflict_pushes, handle_client_rx_compute, pump_large_pulls,
    retry_stalled_pulls, send_small_pack_need_batches, wait_client_wire_or_compute,
  },
  *,
};

fn check_client_timeout<L: AsyncLink<SlabPage> + 'static>(
  conn: &HioMpConn<L>,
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
#[expect(
  clippy::too_many_arguments,
  reason = "sync execution needs the context, connection, streams, config, scope, and plan"
)]
pub(crate) async fn execute_sync<L: AsyncLink<SlabPage> + 'static>(
  ctx: &mut TransferCtx,
  conn: &HioMpConn<L>,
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
