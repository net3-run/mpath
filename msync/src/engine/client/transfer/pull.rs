//! Client pull scheduling, retries and pack-need batching.

use super::*;

pub(super) async fn wait_client_wire_or_compute(
  ctx: &mut TransferCtx,
  handle: &MpShardHandle,
  wait_slice: Duration,
) -> Result<ClientWaitOutcome> {
  match select(timeout(wait_slice, handle.recv()), ctx.pool.recv()).await {
    Either::Left(Ok(Some(chunk))) => Ok(ClientWaitOutcome::Frames(
      ctx.decode_chunk_frames(handle, chunk)?,
    )),
    Either::Left(Ok(None)) => Ok(ClientWaitOutcome::Eof),
    Either::Left(Err(_)) => Ok(ClientWaitOutcome::SliceTimeout),
    Either::Right(out_res) => Ok(ClientWaitOutcome::Compute(out_res?)),
  }
}

pub(super) async fn pump_large_pulls(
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
pub(super) async fn retry_stalled_pulls(
  ctx: &mut TransferCtx,
  handle: &MpShardHandle,
  ctrl_tx: u32,
  conn: &HioMpConn<impl AsyncLink<SlabPage> + 'static>,
  pull_state: &mut ClientPullState,
) -> Result<()> {
  ctx
    .dispatch_stalled_retries(
      handle,
      ctrl_tx,
      conn.srtt(),
      &mut pull_state.pending_sig_map,
    )
    .await
}

pub(super) async fn send_small_pack_need_batches(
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

pub(super) async fn handle_client_rx_compute(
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

pub(super) async fn apply_pull_pack_batch(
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
  async_write_atomic_batch(&ctx.root, write_li, &mut ctx.created_dir_set).await?;
  for (orig_path, write_willow, write_rel, meta) in commit_li {
    pull_state.pending_small_pull_set.remove(&orig_path);
    ctx
      .record_packed_entry(&orig_path, write_willow, write_rel, &meta, local_subspace)
      .await?;
  }
  Ok(())
}

#[expect(
  clippy::too_many_arguments,
  reason = "conflict flush needs the transfer context, scheduler, and queued lists"
)]
pub(super) async fn flush_conflict_pushes(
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
