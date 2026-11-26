mod handler;
mod handshake;
mod manifest;

use std::{
  mem,
  time::{Duration, Instant},
};

use bytes::Bytes;
use handler::{
  ChunkNeedReq, ServerPeer, flush_small_need, handle_chunk_need, handle_fetch_meta_req,
  handle_rbsr_req,
};
use handshake::server_handshake;
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use log::debug;
use manifest::{ManifestPeer, apply_manifest_entry_li, apply_tombstone};
use mpath_core::StreamClass;
use mpath_link::AsyncLink;
use mpath_qio::{QioMpConn, SlabPage};
use qio::time::timeout;

use crate::{
  Error, Result,
  auth::{SeedPolicy, SyncAuth},
  catalog::CatalogEntry,
  engine::{
    SyncConfig, SyncStats,
    client::decompress_manifest,
    common::{MAX_RX_PIPELINE, PackApply, TransferCtx},
  },
  ignore::IgnoreConfig,
  pipeline::ComputePool,
  proto::SyncFrame,
  slab::PackBatchEntry,
  space::{SyncScope, willow_to_rel_path},
};

/// Upper bound on pack frames held while waiting for their manifest.
const MAX_DEFERRED_PACK_CNT: usize = 64;
/// Upper bound on decoded payload bytes held in deferred pack frames (24 MiB).
const MAX_DEFERRED_PACK_BYTE_CNT: usize = 24 * 1024 * 1024;

struct DeferredPack {
  entry_li: Vec<(PackBatchEntry, Bytes)>,
  byte_cnt: usize,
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
  for item in indexed_li {
    if collect_seen {
      seen_rel.insert(item.rel_path);
    }
    ctx.catalog.put(item.entry);
  }
  if collect_seen {
    ctx
      .run_baseline_delete(&ignore_filter, cfg.subdir.clone(), seen_rel, local_subspace)
      .await?;
  }

  let mut pending_small_push_set = HashSet::new();
  let mut req_stream_map: HashMap<u32, u32> = HashMap::new();
  let mut next_batch_id = 1u32;
  let mut done_received = false;
  let mut dirty = false;
  let mut decompress_inflight: HashSet<u64> = HashSet::new();
  // Pack frames may overtake their manifest on unordered multipath streams.
  let mut deferred_pack_li: Vec<DeferredPack> = Vec::new();
  let mut deferred_pack_byte_cnt = 0usize;
  let peer = ServerPeer {
    handle,
    ctrl_tx,
    auth: &auth,
    session: &session,
  };

  // 3. Main server loop.
  loop {
    ctx.sync_net_speed(&conn);

    let mut frame_li = match ctx.recv_frame_batch(handle, cfg.io_timeout).await {
      Ok(li) => li,
      Err(Error::UnexpectedEof) => break,
      Err(err) => return Err(err),
    };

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

      if !matches!(frame, SyncFrame::DataFrame { .. }) && !decompress_inflight.is_empty() {
        let _ = ctx
          .drain_decompress_jobs(&mut decompress_inflight, 0)
          .await?;
      }

      match frame {
        SyncFrame::Subscribe { area, .. } => {
          if scope.area.path_prefix.is_prefix_of(&area.path_prefix) {
            scope = SyncScope::for_prefix(area.path_prefix.clone(), None);
          }
          if cfg.seed_policy != SeedPolicy::Off {
            let digest_li = ctx.catalog.seedable_digest_li(&scope.area.path_prefix);
            ctx
              .send_frame(
                handle,
                ctrl_tx,
                &SyncFrame::SeedOffer {
                  seed_policy: cfg.seed_policy,
                  area: scope.area.clone(),
                  digest_li,
                },
              )
              .await?;
          }
        }
        SyncFrame::RbsrRangeReq {
          req_id,
          slice,
          summary,
        } => {
          handle_rbsr_req(&mut ctx, &peer, req_id, &slice, summary).await?;
        }
        SyncFrame::FetchMetaReq {
          req_id,
          path_prefix,
        } => {
          handle_fetch_meta_req(&mut ctx, &peer, req_id, &path_prefix).await?;
        }
        SyncFrame::ChunkNeed {
          req_id,
          path,
          expected_root,
          stream_class,
          selection,
        } => {
          dirty = true;
          let queued_small = handle_chunk_need(
            &mut ctx,
            &peer,
            cfg.seed_policy,
            &mut req_stream_map,
            &mut small_need_li,
            ChunkNeedReq {
              req_id,
              path,
              expected_root,
              stream_class,
              selection,
            },
          )
          .await?;
          if queued_small && idx >= frame_li.len() && small_need_li.len() < 512 {
            if let Ok(Some(extra)) = timeout(Duration::from_millis(2), handle.recv()).await {
              ctx.counter.record_wire_rx(extra.data.len());
              for f in ctx.mux.push(extra.stream, &extra.data)? {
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
          if let Some(&stream) = req_stream_map.get(&req_id) {
            handle.set_stream_class(stream, stream_class).await?;
          }
        }
        SyncFrame::ManifestBatch {
          comp_type, payload, ..
        } => {
          dirty = true;
          ctx.counter.record_codec(comp_type, payload.len());
          let meta_li = decompress_manifest(&mut ctx.pool, comp_type, payload).await?;
          apply_manifest_entry_li(
            &mut ctx,
            ManifestPeer {
              handle,
              ctrl_tx,
              auth: &auth,
              session: &session,
            },
            meta_li,
            &mut pending_small_push_set,
            &mut decompress_inflight,
          )
          .await?;
        }
        SyncFrame::PackBatchFrame {
          comp_type, payload, ..
        } => {
          if !session.can_write {
            return Err(Error::Permission("write denied".to_owned()));
          }
          if deferred_pack_li.len() >= MAX_DEFERRED_PACK_CNT
            || deferred_pack_byte_cnt.saturating_add(payload.len()) > MAX_DEFERRED_PACK_BYTE_CNT
          {
            return Err(Error::Protocol);
          }
          dirty = true;
          // Unpack once here so waiting for an out-of-order manifest never
          // re-runs Zstd/BLAKE3 or double-counts frame telemetry.
          let entry_li = ctx.unpack_pack_batch(comp_type, payload).await?;
          match ctx
            .apply_unpacked_pack_batch(
              &entry_li,
              session.peer_subspace,
              Some((&auth, &session)),
              &pending_small_push_set,
              true,
              true,
            )
            .await?
          {
            PackApply::Applied(applied_li) => {
              for path in applied_li {
                pending_small_push_set.remove(&path);
              }
            }
            PackApply::PendingManifest => {
              let byte_cnt: usize = entry_li.iter().map(|(_, data)| data.len()).sum();
              if deferred_pack_li.len() >= MAX_DEFERRED_PACK_CNT
                || deferred_pack_byte_cnt.saturating_add(byte_cnt) > MAX_DEFERRED_PACK_BYTE_CNT
              {
                return Err(Error::Protocol);
              }
              deferred_pack_byte_cnt += byte_cnt;
              deferred_pack_li.push(DeferredPack { entry_li, byte_cnt });
            }
          }
        }
        SyncFrame::DataFrame {
          path,
          chunk_index,
          offset,
          chunk_digest,
          comp_type,
          payload,
          ..
        } => {
          dirty = true;
          if let Some(job_id) = ctx
            .submit_inbound_data_frame(&path, chunk_index, offset, chunk_digest, comp_type, payload)
            .await?
          {
            decompress_inflight.insert(job_id);
            if decompress_inflight.len() >= MAX_RX_PIPELINE {
              let _ = ctx
                .drain_decompress_jobs(&mut decompress_inflight, MAX_RX_PIPELINE / 2)
                .await?;
            }
          }
        }
        SyncFrame::Tombstone(meta) => {
          if !auth.can_write(&session, &meta.path) {
            return Err(Error::Permission(meta.path.to_string()));
          }
          dirty = true;
          apply_tombstone(&mut ctx, meta.subspace, meta.path, meta.timestamp).await?;
        }
        SyncFrame::NotifyDelta {
          upsert_li,
          tombstone_li,
          ..
        } => {
          if !tombstone_li.is_empty() || !upsert_li.is_empty() {
            dirty = true;
          }
          for tm in tombstone_li {
            if auth.can_write(&session, &tm.path) {
              apply_tombstone(&mut ctx, tm.subspace, tm.path, tm.timestamp).await?;
            }
          }
          if !upsert_li.is_empty() {
            apply_manifest_entry_li(
              &mut ctx,
              ManifestPeer {
                handle,
                ctrl_tx,
                auth: &auth,
                session: &session,
              },
              upsert_li,
              &mut pending_small_push_set,
              &mut decompress_inflight,
            )
            .await?;
          }
        }
        SyncFrame::Done { .. } => {
          debug!("server: received Done");
          done_received = true;
        }
        _ => {}
      }
      if idx == frame_li.len()
        && !decompress_inflight.is_empty()
        && decompress_inflight.len() < MAX_RX_PIPELINE
      {
        let extra = ctx.try_recv_frame_batch(handle)?;
        if !extra.is_empty() {
          frame_li.extend(extra);
        }
      }
    }

    if !decompress_inflight.is_empty() {
      let _ = ctx
        .drain_decompress_jobs(&mut decompress_inflight, 0)
        .await?;
    }

    if !deferred_pack_li.is_empty() {
      let mut retry_li = Vec::with_capacity(deferred_pack_li.len());
      let mut next_byte_cnt = 0usize;
      for pack in mem::take(&mut deferred_pack_li) {
        match ctx
          .apply_unpacked_pack_batch(
            &pack.entry_li,
            session.peer_subspace,
            Some((&auth, &session)),
            &pending_small_push_set,
            true,
            true,
          )
          .await?
        {
          PackApply::Applied(applied_li) => {
            for path in applied_li {
              pending_small_push_set.remove(&path);
            }
          }
          PackApply::PendingManifest => {
            next_byte_cnt += pack.byte_cnt;
            retry_li.push(pack);
          }
        }
      }
      deferred_pack_li = retry_li;
      deferred_pack_byte_cnt = next_byte_cnt;
      if done_received && !deferred_pack_li.is_empty() {
        return Err(Error::Protocol);
      }
    }

    if !small_need_li.is_empty() {
      flush_small_need(
        &mut ctx,
        handle,
        high_tx,
        smooth_tx,
        small_need_li,
        &mut next_batch_id,
      )
      .await?;
    }

    if done_received
      && ctx.active_dl_map.is_empty()
      && pending_small_push_set.is_empty()
      && deferred_pack_li.is_empty()
    {
      for entry in ctx.catalog.iter_prefix(&scope.area.path_prefix) {
        if entry.tombstone {
          dirty = true;
          ctx
            .baseline
            .remove(&willow_to_rel_path(&entry.lengthy.entry.path));
        }
      }
      if !cfg.dry_run && dirty {
        ctx.save_local_state().await?;
      }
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
      // Wait for client to receive Done and close, avoiding premature local close.
      let close_wait = cfg.io_timeout.min(Duration::from_secs(10));
      loop {
        match ctx.recv_frame_batch(handle, close_wait).await {
          Ok(_) => {}
          Err(Error::UnexpectedEof | Error::Timeout) => break,
          Err(err) => return Err(err),
        }
      }
      break;
    }
  }

  let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
  let (total_files, logical_bytes) = ctx.catalog.logical_total(&scope.area.path_prefix);
  let root_digest = ctx.catalog.directory_root_digest(&scope.area.path_prefix);
  let mp_stat = conn.stats();
  let ports_used = super::active_port_cnt(&conn);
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
