use std::{
  mem,
  time::{Duration, Instant},
};

use bytes::Bytes;
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use log::debug;
use mpath_core::StreamClass;
use mpath_link::AsyncLink;
use mpath_qio::{QioMpConn, SlabPage};

use crate::{
  Error, Result,
  catalog::CatalogEntry,
  chunk::SMALL_FILE_MAX,
  engine::{
    SyncConfig,
    client::plan::{SyncPlan, queue_push_entry},
    common::{
      EarlyDataFrame, InboundChunkSig, MAX_EAGER_PUSH_BYTES, MAX_RX_PIPELINE, PendingSig,
      TransferCtx, random_nonce,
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

pub(crate) fn transfer_io_timeout(cfg: &SyncConfig) -> Duration {
  if cfg.stall_timeout.is_zero() {
    cfg.io_timeout
  } else {
    cfg
      .io_timeout
      .max(cfg.stall_timeout.saturating_add(STALL_TIMEOUT_MARGIN))
  }
}

pub(crate) async fn execute_pull<L: AsyncLink<SlabPage> + 'static>(
  ctx: &mut TransferCtx,
  conn: &QioMpConn<L>,
  ctrl_tx: u32,
  cfg: &SyncConfig,
  local_subspace: SubspaceId,
  plan: &mut SyncPlan,
) -> Result<()> {
  let handle = conn.handle();
  debug!(
    "client: plan pull_small={} pull_large={} push_meta={} push_small={} push_large={}",
    plan.pull_small_li.len(),
    plan.pull_large_li.len(),
    plan.push_meta_li.len(),
    plan.push_small_li.len(),
    plan.push_large_map.len()
  );
  let mut pending_small_pull_set: HashSet<WillowPath> = HashSet::new();
  let mut pending_sig_map: HashMap<u32, PendingSig> = HashMap::new();
  let mut next_need_id = 1u32;

  for small in &plan.pull_small_li {
    let rid = next_need_id;
    next_need_id = next_need_id.wrapping_add(1);
    let file_id = ctx
      .remote_id_by_path(&small.lengthy.entry.path)
      .ok_or(Error::Protocol)?;
    pending_small_pull_set.insert(small.lengthy.entry.path.clone());
    ctx
      .send_frame(
        handle,
        ctrl_tx,
        &SyncFrame::ChunkNeed {
          req_id: rid,
          file_id,
          expected_root: small.lengthy.entry.payload_digest,
          stream_class: StreamClass::Highspeed,
          selection: ChunkSelection::FullFile,
        },
      )
      .await?;
  }

  for large in &plan.pull_large_li {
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
    let rid = next_need_id;
    next_need_id = next_need_id.wrapping_add(1);
    let mut staged_remote = large.clone();
    if plan.conflict_remap.contains_key(&path) {
      staged_remote.lengthy.entry.path = WillowPath::parse(&target_rel)?;
    }
    if has_local_baseline {
      pending_sig_map.insert(
        file_id,
        PendingSig {
          remote: staged_remote,
          stream_class: StreamClass::Highspeed,
        },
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
        .send_frame(
          handle,
          ctrl_tx,
          &SyncFrame::ChunkNeed {
            req_id: rid,
            file_id,
            expected_root: large.lengthy.entry.payload_digest,
            stream_class: StreamClass::Highspeed,
            selection: ChunkSelection::FullFile,
          },
        )
        .await?;
    }
  }

  let mut decompress_inflight: HashSet<u64> = HashSet::new();
  while !pending_small_pull_set.is_empty()
    || !pending_sig_map.is_empty()
    || !ctx.active_dl_map.is_empty()
  {
    ctx.sync_net_speed(conn);
    // Poll the wire first; when it is momentarily idle keep consuming one
    // completed decompress/write at a time instead of draining the whole
    // pipeline at batch boundaries.
    let mut frame_li = ctx.try_recv_frame_batch(handle)?;
    if frame_li.is_empty() {
      if decompress_inflight.is_empty() {
        frame_li = ctx
          .recv_frame_batch(handle, transfer_io_timeout(cfg))
          .await?;
      } else {
        let keep_cnt = decompress_inflight.len() - 1;
        let _ = ctx
          .drain_decompress_jobs(&mut decompress_inflight, keep_cnt)
          .await?;
        continue;
      }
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
              &pending_small_pull_set,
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
              pending_small_pull_set.remove(&orig_path);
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
            pending_small_pull_set.remove(&orig_path);
            ctx
              .record_packed_entry(&orig_path, write_willow, write_rel, &meta, local_subspace)
              .await?;
          }
        }
        SyncFrame::ChunkSig {
          file_id,
          chunk_avg_len,
          comp_type,
          payload,
          ..
        } => {
          let _ = ctx
            .complete_pending_sig(
              handle,
              ctrl_tx,
              InboundChunkSig {
                file_id,
                chunk_avg_len,
                comp_type,
                payload,
              },
              &mut pending_sig_map,
              &mut decompress_inflight,
            )
            .await?;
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
            decompress_inflight.insert(job_id);
            if decompress_inflight.len() >= MAX_RX_PIPELINE {
              let _ = ctx
                .drain_decompress_jobs(&mut decompress_inflight, MAX_RX_PIPELINE / 2)
                .await?;
            }
          }
        }
        SyncFrame::ErrorMsg { code, message } => {
          return Err(map_remote_error(code, message));
        }
        _ => {}
      }
      if idx == frame_li.len() && decompress_inflight.len() < MAX_RX_PIPELINE {
        let extra = ctx.try_recv_frame_batch(handle)?;
        if !extra.is_empty() {
          frame_li.extend(extra);
        }
      }
    }
  }

  for (_orig, conflict_rel) in mem::take(&mut plan.conflict_extra_push) {
    let cw = WillowPath::parse(&conflict_rel)?;
    if let Some(entry) = ctx.catalog.get(&cw).cloned() {
      let file_id = ctx.alloc_local_file_id(&cw);
      queue_push_entry(
        file_id,
        entry,
        &mut plan.push_meta_li,
        &mut plan.push_small_li,
        &mut plan.push_large_map,
      );
    }
  }
  Ok(())
}

pub(crate) async fn execute_push<L: AsyncLink<SlabPage> + 'static>(
  ctx: &mut TransferCtx,
  conn: &QioMpConn<L>,
  ctrl_tx: u32,
  high_tx: u32,
  cfg: &SyncConfig,
  scope: &SyncScope,
  plan: &SyncPlan,
) -> Result<(u64, u64, PayloadDigest)> {
  let handle = conn.handle();
  if !plan.push_meta_li.is_empty() {
    ctx
      .send_manifest_batch_li(handle, ctrl_tx, &plan.push_meta_li, 1)
      .await?;
    for meta in &plan.push_meta_li {
      let rel = meta.lengthy.entry.path.as_rel().to_owned();
      if !meta.tombstone {
        ctx.baseline.set(rel, meta.lengthy.entry.payload_digest);
      } else {
        ctx.baseline.remove(&rel);
      }
    }
  }
  if !plan.push_small_li.is_empty() {
    ctx
      .stream_small_pack_batch_li(conn, high_tx, &plan.push_small_li, 1)
      .await?;
  }

  // Zero-RTT eager push for large files when the peer does NOT already hold a
  // large baseline (skip delta candidates, which use 2-phase GetSig/ChunkSig).
  // Sort candidates by canonical path so budget selection is deterministic.
  let eager_budget = MAX_EAGER_PUSH_BYTES as u64;
  let mut candidate_li: Vec<&CatalogEntry> = plan
    .push_large_map
    .values()
    .filter(|entry| !entry.chunk_li.is_empty())
    .collect();
  candidate_li.sort_by(|a, b| a.lengthy.entry.path.cmp(&b.lengthy.entry.path));
  let mut eager_li: Vec<(u32, &CatalogEntry)> = Vec::new();
  let mut eager_bytes = 0u64;
  for entry in candidate_li {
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
      let file_id = ctx.alloc_local_file_id(path);
      eager_li.push((file_id, entry));
    }
  }
  ctx.remote_meta_map.clear();
  let mut eager_sent_map: HashMap<u32, EagerSent> = HashMap::with_capacity(eager_li.len());
  for (file_id, entry) in eager_li {
    eager_sent_map.insert(file_id, EagerSent::All);
    let index_li = all_chunk_index_li(entry);
    ctx
      .stream_file_chunk_li(conn, high_tx, 0, file_id, entry, &index_li)
      .await?;
  }

  let (file_cnt, logical_byte_cnt) = ctx.catalog.logical_total(&scope.area.path_prefix);
  let root_digest = ctx.catalog.directory_root_digest(&scope.area.path_prefix);
  debug!("client: sending Done, waiting Done ack");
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

  const PROGRESS_STEP_BYTE: u64 = 32 * 1024;
  let io_wait = transfer_io_timeout(cfg);
  let wait_slice = io_wait.min(Duration::from_secs(2));
  let mut last_progress = Instant::now();
  let mut min_backlog = u64::MAX;

  loop {
    ctx.sync_net_speed(conn);
    let frame_li = match ctx.recv_frame_batch(handle, wait_slice).await {
      Ok(frame_li) => {
        last_progress = Instant::now();
        frame_li
      }
      Err(Error::Timeout) => {
        let st = conn.stats();
        let backlog = st.send_queue.saturating_add(st.inflight);
        if backlog.saturating_add(PROGRESS_STEP_BYTE) <= min_backlog
          || (backlog == 0 && min_backlog > 0)
        {
          min_backlog = backlog;
          last_progress = Instant::now();
          continue;
        }
        if last_progress.elapsed() >= io_wait {
          return Err(Error::Timeout);
        }
        continue;
      }
      Err(err) => return Err(err),
    };
    let mut done_ack = false;
    for (_, frame) in frame_li {
      match frame {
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
              .send_chunk_sig(handle, ctrl_tx, req_id, file_id, entry)
              .await?;
            min_backlog = u64::MAX;
            last_progress = Instant::now();
          }
        }
        SyncFrame::ChunkNeed {
          req_id,
          file_id,
          selection,
          ..
        } => {
          let Some(path) = ctx.local_path_by_id(file_id).cloned() else {
            continue;
          };
          let Some(entry) = plan.push_large_map.get(&path) else {
            continue;
          };
          let sent = eager_sent_map.get(&file_id);
          if matches!(sent, Some(EagerSent::All)) {
            continue;
          }
          let index_li = pending_chunk_index_li(entry, &selection, sent);
          if !index_li.is_empty() {
            ctx
              .stream_file_chunk_li(conn, high_tx, req_id, file_id, entry, &index_li)
              .await?;
            min_backlog = u64::MAX;
            last_progress = Instant::now();
          }
        }
        SyncFrame::Done { .. } => {
          done_ack = true;
        }
        SyncFrame::ErrorMsg { code, message } => {
          return Err(map_remote_error(code, message));
        }
        _ => {}
      }
    }
    if done_ack {
      break;
    }
  }
  Ok((file_cnt, logical_byte_cnt, root_digest))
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

/// Chunks already streamed eagerly before the peer's `ChunkNeed` request.
enum EagerSent {
  All,
}

/// Expands every chunk index of `entry` in ascending order.
fn all_chunk_index_li(entry: &CatalogEntry) -> Vec<u32> {
  let cnt = u32::try_from(entry.chunk_li.len()).unwrap_or(u32::MAX);
  (0..cnt).collect()
}

/// Resolves the requested chunk indices, skipping already-streamed eager pushes.
fn pending_chunk_index_li(
  entry: &CatalogEntry,
  selection: &ChunkSelection,
  sent: Option<&EagerSent>,
) -> Vec<u32> {
  if matches!(sent, Some(EagerSent::All)) {
    return Vec::new();
  }
  let mut index_li = selection.to_index_li();
  if index_li.is_empty() {
    index_li = all_chunk_index_li(entry);
  }
  index_li
}

pub(crate) fn map_remote_error(code: u16, message: String) -> Error {
  if code == 403 && message.contains("seeding") {
    Error::SeedDenied
  } else if code == 403 {
    Error::Permission(message)
  } else if code == 404 {
    Error::NotFound(message)
  } else {
    Error::Protocol
  }
}
