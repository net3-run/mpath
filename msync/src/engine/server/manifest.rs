use std::sync::Arc;

use bytes::Bytes;
use ihash::HashSet;
use mpath_compio::MpShardHandle;
use mpath_core::StreamClass;

use crate::{
  Error, Result,
  auth::{AuthSession, SyncAuth},
  catalog::CatalogEntry,
  chunk::{FileChunkIndex, SMALL_FILE_MAX, empty_chunk_li},
  engine::common::{TransferCtx, random_nonce},
  model::{Entry, Path as WillowPath, PayloadDigest, SubspaceId, Timestamp},
  pipeline::{
    ComputeOutput, ComputeTask, async_remove_optional, async_write_atomic, is_valid_sync_rel,
  },
  proto::{ChunkSelection, SyncEntryMeta, SyncFrame},
  space::{rel_to_fs_path, willow_to_rel_path},
};

pub(crate) async fn apply_tombstone(
  ctx: &mut TransferCtx,
  subspace: SubspaceId,
  path: WillowPath,
  timestamp: Timestamp,
) -> Result<()> {
  let rel = willow_to_rel_path(&path);
  if ctx.is_ignored_rel(&rel) {
    return Ok(());
  }
  if is_valid_sync_rel(&rel) {
    let fs_path = rel_to_fs_path(&ctx.root, &rel)?;
    async_remove_optional(&fs_path).await?;
    ctx.baseline.remove(&rel);
    ctx.cache.remove(&rel);
  }
  let entry = Entry::new(subspace, path, timestamp, 0, PayloadDigest::ZERO);
  ctx.catalog.put(CatalogEntry::tombstone_entry(entry));
  Ok(())
}

/// Endpoint context shared while applying incoming manifest entries.
pub(crate) struct ManifestPeer<'a, A: SyncAuth> {
  pub handle: &'a MpShardHandle,
  pub ctrl_tx: u32,
  pub auth: &'a A,
  pub session: &'a AuthSession,
}

pub(crate) async fn apply_manifest_entry_li<A: SyncAuth>(
  ctx: &mut TransferCtx,
  peer: ManifestPeer<'_, A>,
  meta_li: Vec<SyncEntryMeta>,
  pending_small_push_set: &mut HashSet<WillowPath>,
  decompress_inflight: &mut HashSet<u64>,
) -> Result<()> {
  let ManifestPeer {
    handle,
    ctrl_tx,
    auth,
    session,
  } = peer;
  for meta in meta_li {
    let path = meta.lengthy.entry.path.clone();
    if !auth.can_write(session, &path) {
      return Err(Error::Permission(path.to_string()));
    }
    let rel = willow_to_rel_path(&path);
    if !is_valid_sync_rel(&rel) {
      return Err(Error::PathEscape);
    }
    if ctx.is_ignored_rel(&rel) {
      ctx.discard_early_data_for_path(&path);
      continue;
    }
    let remote = CatalogEntry::from_remote_meta(meta);
    ctx.remote_meta_map.insert(path.clone(), remote.clone());

    if remote.tombstone {
      ctx.discard_early_data_for_path(&path);
      apply_tombstone(
        ctx,
        remote.lengthy.entry.subspace,
        path,
        remote.lengthy.entry.timestamp,
      )
      .await?;
      continue;
    }

    if remote.lengthy.entry.payload_len == 0 {
      ctx.discard_early_data_for_path(&path);
      async_write_atomic(&ctx.root, &rel, Bytes::new(), random_nonce()?).await?;
      let mut complete = remote.clone();
      complete.lengthy.set_available(0);
      ctx.catalog.put(complete);
      ctx
        .baseline
        .set(rel.clone(), remote.lengthy.entry.payload_digest);
      ctx.cache.upsert(
        rel,
        FileChunkIndex {
          mtime_ns: remote.lengthy.entry.timestamp.as_u64(),
          size: 0,
          root_digest: remote.lengthy.entry.payload_digest,
          chunk_li: empty_chunk_li(),
        },
      );
      continue;
    }

    if let Some(cur) = ctx.catalog.get(&path)
      && !cur.tombstone
      && cur.lengthy.is_complete()
      && cur.lengthy.entry.payload_digest == remote.lengthy.entry.payload_digest
    {
      ctx.discard_early_data_for_path(&path);
      continue;
    }

    if remote.lengthy.entry.payload_len as usize <= SMALL_FILE_MAX {
      ctx.discard_early_data_for_path(&path);
      pending_small_push_set.insert(path);
      continue;
    }

    let local_chunk_li = ctx
      .catalog
      .get(&path)
      .map(|e| Arc::clone(&e.chunk_li))
      .unwrap_or_else(empty_chunk_li);
    let job_id = ctx.pool.next_id();
    ctx
      .pool
      .submit(ComputeTask::BuildDelta {
        job_id,
        rel_path: rel.clone(),
        remote_chunk_li: Arc::clone(&remote.chunk_li),
        local_chunk_li,
      })
      .await?;
    let ComputeOutput::BuildDelta { plan, .. } = ctx.pool.recv_job(job_id).await? else {
      return Err(Error::Protocol);
    };
    let req_id = ctx.alloc_req_id();
    if let Some(active) = ctx.begin_delta_download(&remote, &plan).await? {
      let selection = ChunkSelection::from_missing(&plan.missing_index_li, plan.total_chunk_cnt);
      ctx.active_dl_map.insert(path.clone(), active);
      ctx
        .drain_early_data_for_path(&path, decompress_inflight)
        .await?;
      ctx
        .send_frame(
          handle,
          ctrl_tx,
          &SyncFrame::ChunkNeed {
            req_id,
            path,
            expected_root: remote.lengthy.entry.payload_digest,
            stream_class: StreamClass::Highspeed,
            selection,
          },
        )
        .await?;
    } else {
      ctx.discard_early_data_for_path(&path);
      let mut complete = remote.clone();
      complete
        .lengthy
        .set_available(complete.lengthy.entry.payload_len);
      ctx.catalog.put(complete);
      ctx
        .baseline
        .set(rel.clone(), remote.lengthy.entry.payload_digest);
      ctx.cache.upsert(
        rel,
        FileChunkIndex {
          mtime_ns: remote.lengthy.entry.timestamp.as_u64(),
          size: remote.lengthy.entry.payload_len,
          root_digest: remote.lengthy.entry.payload_digest,
          chunk_li: remote.chunk_li,
        },
      );
    }
  }
  Ok(())
}
