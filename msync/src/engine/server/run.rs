//! `msync serve` session driver.

use super::{
  dispatch::{DispatchArgs, dispatch_frames},
  *,
};
use crate::engine::active_port_cnt;

pub async fn run_server_conn<L: AsyncLink<SlabPage> + 'static, A: SyncAuth + 'static>(
  conn: HioMpConn<L>,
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
  let mut ctx =
    TransferCtx::init(cfg.root.clone(), pool, cfg.upload_limit_kbps, cfg.dry_run).await?;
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
  ctx.apply_local_scan(
    indexed_li,
    &ignore_filter,
    cfg.subdir.as_ref(),
    local_subspace,
    cfg.delete,
  );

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
    ports_used = ports_used.max(active_port_cnt(&conn));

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
    dispatch_frames(DispatchArgs {
      ctx: &mut ctx,
      conn: &conn,
      cfg: &cfg,
      handle,
      ctrl_tx,
      auth: &auth,
      session: &session,
      peer: &peer,
      tx_sched: &mut tx_sched,
      state: &mut state,
      scope: &mut scope,
      frame_li: &mut frame_li,
      small_need_li: &mut small_need_li,
      progress: &mut progress,
    })
    .await?;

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
    ports_used = ports_used.max(active_port_cnt(&conn));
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
  ports_used = ports_used.max(active_port_cnt(&conn));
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
