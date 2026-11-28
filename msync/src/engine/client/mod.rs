mod plan;
mod transfer;

use std::{rc::Rc, time::Instant};

use getrandom::fill as rand_fill;
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use log::{Level, debug};
use mpath_core::StreamClass;
use mpath_link::AsyncLink;
use mpath_qio::{QioMpConn, SlabPage};
use plan::plan_sync;
use transfer::{ClientStreams, execute_sync};
pub(crate) use transfer::{decompress_manifest, map_remote_error, transfer_io_timeout};

use crate::{
  Error, Result,
  auth::SyncAuth,
  catalog::CatalogEntry,
  engine::{
    SyncConfig, SyncStats,
    common::{ProgressHandle, TransferCtx},
  },
  ignore::IgnoreConfig,
  model::{AreaSlice, Path as WillowPath},
  pipeline::{ComputePool, is_valid_sync_rel},
  proto::{PROTO_VERSION, SyncFrame, SyncMode},
  space::SyncScope,
};

/// Runs a one-shot client sync (`Push`, `Pull`, or `Bidi`) over `conn`.
pub async fn run_client_conn<L: AsyncLink<SlabPage> + 'static, A: SyncAuth + 'static>(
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
  // The persisted catalog is only reusable for an unscoped whole-tree scan;
  // a `subdir` session would persist a partial view over it.
  ctx.adopt_warm_catalog(cfg.subdir.is_none());

  conn.wait_established(cfg.io_timeout).await?;
  let handle = conn.handle();
  handle.switch_cc(cfg.cc_mode).await?;

  let ctrl_tx = handle.open_stream(StreamClass::Control, true).await?;
  let high_tx = handle.open_stream(StreamClass::Highspeed, false).await?;

  let ignore_cfg = IgnoreConfig {
    respect_gitignore: cfg.respect_gitignore,
    ignore_file: cfg.ignore_file.clone(),
    ignore_rule_li: cfg.ignore_rule_li.clone(),
  };
  let local_subspace = auth.local_subspace();

  let scan_job = ctx
    .start_scan_local_tree(ignore_cfg, cfg.subdir.clone(), local_subspace)
    .await?;

  let scope_prefix = cfg.subdir.clone().unwrap_or_else(WillowPath::root);
  let scope = SyncScope::for_prefix(scope_prefix.clone(), None);

  // 1. Handshake: AuthChallenge -> HandshakeReq -> HandshakeAck (overlapped with local scan).
  debug!("client: established, waiting AuthChallenge");
  let challenge_nonce = loop {
    let frame_li = ctx.recv_frame_batch(handle, cfg.io_timeout).await?;
    let mut found = None;
    for (_, frame) in frame_li {
      if let SyncFrame::AuthChallenge { version, nonce, .. } = frame {
        if version != PROTO_VERSION {
          return Err(Error::Version(version));
        }
        found = Some(nonce);
        break;
      }
    }
    if let Some(n) = found {
      break n;
    }
  };

  let mut client_nonce = [0u8; 32];
  rand_fill(&mut client_nonce)?;
  let proof = auth.make_hello_proof(&challenge_nonce)?;
  ctx
    .send_frame(
      handle,
      ctrl_tx,
      &SyncFrame::HandshakeReq {
        version: PROTO_VERSION,
        subspace: local_subspace,
        client_nonce,
        proof,
        scope_prefix: scope_prefix.clone(),
        mode: cfg.mode,
        conflict_policy: cfg.conflict_policy,
      },
    )
    .await?;

  loop {
    let frame_li = ctx.recv_frame_batch(handle, cfg.io_timeout).await?;
    let mut authed = false;
    for (_, frame) in frame_li {
      if let SyncFrame::HandshakeAck {
        accepted,
        server_subspace,
        server_proof,
        ..
      } = frame
      {
        if !accepted {
          return Err(Error::Auth);
        }
        let _ = auth.verify_peer(&client_nonce, server_subspace, &server_proof)?;
        authed = true;
        break;
      }
    }
    if authed {
      break;
    }
  }

  let (indexed_li, ignore_filter) = ctx.finish_scan_local_tree(scan_job).await?;
  let collect_seen = cfg.delete && cfg.mode != SyncMode::Pull;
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

  // 2. Subscribe & RBSR range reconciliation.
  ctx
    .send_frame(
      handle,
      ctrl_tx,
      &SyncFrame::Subscribe {
        area: scope.area.clone(),
        mode: cfg.mode,
        epoch: 1,
        rule_li: cfg.rule_li.clone(),
      },
    )
    .await?;

  let root_slice = AreaSlice::from_area(&scope.area);
  let root_sum = ctx.catalog.summarise_slice(&root_slice);
  let mut next_rbsr_id = 1u32;
  let init_req_id = next_rbsr_id;
  next_rbsr_id += 1;
  ctx
    .send_frame(
      handle,
      ctrl_tx,
      &SyncFrame::RbsrRangeReq {
        req_id: init_req_id,
        slice: root_slice.clone(),
        summary: root_sum,
      },
    )
    .await?;

  let mut rbsr_slice_map: HashMap<u32, AreaSlice> = HashMap::new();
  rbsr_slice_map.insert(init_req_id, root_slice);
  let mut pending_rbsr_cnt = 1usize;
  let mut mismatched_leaf_li: Vec<AreaSlice> = Vec::new();
  let mut all_matched = false;

  while pending_rbsr_cnt > 0 {
    let frame_li = ctx.recv_frame_batch(handle, cfg.io_timeout).await?;
    for (_, frame) in frame_li {
      match frame {
        SyncFrame::ManifestBatch {
          comp_type, payload, ..
        } => {
          ctx.counter.record_codec(comp_type, payload.len());
          let meta_li = decompress_manifest(&mut ctx.pool, comp_type, payload).await?;
          for meta in meta_li {
            let file_id = meta.file_id;
            let entry = CatalogEntry::from_remote_meta(meta);
            let rel = entry.lengthy.entry.path.as_rel();
            if scope.includes_path(&entry.lengthy.entry.path)
              && is_valid_sync_rel(rel)
              && !ignore_filter.is_ignored(rel, false)
            {
              ctx.register_remote_file_id(file_id, entry.lengthy.entry.path.clone());
              ctx
                .remote_meta_map
                .insert(entry.lengthy.entry.path.clone(), entry);
            }
          }
        }
        SyncFrame::RbsrRangeResp {
          req_id,
          matched,
          subslice_li,
        } => {
          pending_rbsr_cnt = pending_rbsr_cnt.saturating_sub(1);
          let orig_slice = rbsr_slice_map.remove(&req_id);
          if matched && req_id == init_req_id {
            all_matched = true;
          } else if !matched {
            if subslice_li.is_empty() {
              if let Some(sl) = orig_slice {
                mismatched_leaf_li.push(sl);
              }
            } else {
              for (subslice, remote_sum) in subslice_li {
                let local_sum = ctx.catalog.summarise_slice(&subslice);
                if local_sum != remote_sum {
                  let rid = next_rbsr_id;
                  next_rbsr_id = next_rbsr_id.wrapping_add(1);
                  rbsr_slice_map.insert(rid, subslice.clone());
                  pending_rbsr_cnt += 1;
                  ctx
                    .send_frame(
                      handle,
                      ctrl_tx,
                      &SyncFrame::RbsrRangeReq {
                        req_id: rid,
                        slice: subslice,
                        summary: local_sum,
                      },
                    )
                    .await?;
                }
              }
            }
          }
        }
        SyncFrame::ErrorMsg { code, message } => {
          return Err(map_remote_error(code, message));
        }
        _ => {}
      }
    }
  }

  // 3. Plan & execute pulls and pushes (or stop after Done ack on --dry-run).
  let mut plan = plan_sync(
    &mut ctx,
    &cfg,
    &scope,
    local_subspace,
    all_matched,
    &mismatched_leaf_li,
  )
  .await?;

  let (file_cnt, logical_byte_cnt, root_digest) = if cfg.dry_run {
    let (file_cnt, logical_byte_cnt) = ctx.catalog.logical_total(&scope.area.path_prefix);
    let root_digest = ctx.catalog.directory_root_digest(&scope.area.path_prefix);
    ctx
      .send_frame(
        handle,
        ctrl_tx,
        &SyncFrame::Done {
          epoch: 1,
          root_digest,
          logical_byte_cnt,
          file_cnt,
        },
      )
      .await?;
    loop {
      let frame_li = ctx.recv_frame_batch(handle, cfg.io_timeout).await?;
      let mut got_done = false;
      for (_, frame) in frame_li {
        match frame {
          SyncFrame::Done { .. } => {
            got_done = true;
            break;
          }
          SyncFrame::ErrorMsg { code, message } => {
            return Err(map_remote_error(code, message));
          }
          _ => {}
        }
      }
      if got_done {
        break;
      }
    }
    (file_cnt, logical_byte_cnt, root_digest)
  } else {
    let mut progress = if cfg.progress || !cfg.stall_timeout.is_zero() {
      Some(ProgressHandle::spawn(
        &conn,
        Rc::clone(&ctx.logical_progress),
        plan.planned_byte_cnt(),
        cfg.progress,
        cfg.stall_timeout,
      ))
    } else {
      None
    };
    let streams = ClientStreams { ctrl_tx, high_tx };
    let totals = match progress {
      Some(ref prog) => {
        prog
          .race_stall(execute_sync(
            &mut ctx,
            &conn,
            streams,
            &cfg,
            &scope,
            local_subspace,
            &mut plan,
          ))
          .await
      }
      None => {
        execute_sync(
          &mut ctx,
          &conn,
          streams,
          &cfg,
          &scope,
          local_subspace,
          &mut plan,
        )
        .await
      }
    };
    if let Some(prog) = progress.take() {
      prog.finish().await;
    }
    let totals = totals?;
    if log::log_enabled!(Level::Debug) {
      let mut path_li = Vec::new();
      conn.path_stat_into(&mut path_li);
      debug!(
        "client: negotiated path mtu={:?}",
        path_li.iter().map(|path| path.mtu).collect::<Vec<_>>()
      );
    }
    ctx.finish_local_state().await?;
    totals
  };

  let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
  let mp_stat = conn.stats();
  let ports_used = super::active_port_cnt(&conn);
  let secs = (elapsed_ms as f64 / 1000.0).max(0.001);
  let throughput_mbps = (ctx.counter.wire_byte_cnt as f64 * 8.0) / (secs * 1_000_000.0);

  let _ = handle.close().await;
  ctx.pool.shutdown();

  Ok(SyncStats {
    elapsed_ms,
    total_files: file_cnt,
    logical_bytes: logical_byte_cnt,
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
    planned_push_li: plan.planned_push_li,
    planned_pull_li: plan.planned_pull_li,
    planned_delete_li: plan.planned_delete_li,
  })
}
