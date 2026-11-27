use std::collections::VecDeque;

use bytes::Bytes;
use ihash::{HashMap, HashSet};
use mpath_core::StreamClass;
use mpath_link::AsyncLink;
use mpath_qio::{MpShardHandle, SlabPage};

use super::handler::ServerPeer;
use crate::{
  Error, Result,
  auth::SyncAuth,
  catalog::CatalogEntry,
  chunk::{FileChunkIndex, SMALL_FILE_MAX, empty_chunk_li},
  engine::common::{MAX_ACTIVE_LARGE_FILES, PendingSig, TransferCtx, random_nonce},
  model::{Entry, Path as WillowPath, PayloadDigest, SubspaceId, Timestamp},
  pipeline::{async_remove_optional, async_write_atomic, is_valid_sync_rel},
  proto::{ChunkSelection, SyncEntryMeta, SyncFrame},
  space::rel_to_fs_path,
};

pub(crate) async fn apply_tombstone(
  ctx: &mut TransferCtx,
  subspace: SubspaceId,
  path: WillowPath,
  timestamp: Timestamp,
) -> Result<()> {
  let rel = path.as_rel();
  if ctx.is_ignored_rel(rel) {
    return Ok(());
  }
  if is_valid_sync_rel(rel) {
    let fs_path = rel_to_fs_path(&ctx.root, rel)?;
    async_remove_optional(&fs_path).await?;
    ctx.baseline.remove(rel);
    ctx.cache.remove(rel);
  }
  let entry = Entry::new(subspace, path, timestamp, 0, PayloadDigest::ZERO);
  ctx.catalog.put(CatalogEntry::tombstone_entry(entry));
  Ok(())
}

pub(crate) async fn apply_manifest_entry_li<L: AsyncLink<SlabPage> + 'static, A: SyncAuth>(
  ctx: &mut TransferCtx,
  peer: &ServerPeer<'_, L, A>,
  meta_li: Vec<SyncEntryMeta>,
  pending_small_push_set: &mut HashSet<WillowPath>,
  queued_large_push: &mut VecDeque<(u32, CatalogEntry)>,
) -> Result<()> {
  let &ServerPeer { auth, session, .. } = peer;
  for meta in meta_li {
    let file_id = meta.file_id;
    let path = meta.lengthy.entry.path.clone();
    if !auth.can_write(session, &path) {
      return Err(Error::Permission(path.to_string()));
    }
    let rel = path.as_rel();
    if !is_valid_sync_rel(rel) {
      return Err(Error::PathEscape);
    }
    if ctx.is_ignored_rel(rel) {
      ctx.discard_early_data(file_id);
      continue;
    }
    ctx.register_remote_file_id(file_id, path.clone());
    let remote = CatalogEntry::from_remote_meta(meta);

    if remote.tombstone {
      ctx.discard_early_data(file_id);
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
      ctx.discard_early_data(file_id);
      let rel_owned = rel.to_owned();
      let mtime_ns = remote.lengthy.entry.timestamp.as_u64();
      async_write_atomic(
        &ctx.root,
        &rel_owned,
        Bytes::new(),
        random_nonce()?,
        mtime_ns,
      )
      .await?;
      let mut complete = remote;
      complete.lengthy.set_available(0);
      ctx
        .baseline
        .set(rel_owned.clone(), complete.lengthy.entry.payload_digest);
      ctx.cache.upsert(
        rel_owned,
        FileChunkIndex {
          mtime_ns,
          size: 0,
          chunk_avg_len: 0,
          root_digest: complete.lengthy.entry.payload_digest,
          chunk_li: empty_chunk_li(),
        },
      );
      ctx.catalog.put(complete);
      continue;
    }

    if let Some(cur) = ctx.catalog.get(&path)
      && !cur.tombstone
      && cur.lengthy.is_complete()
      && cur.lengthy.entry.payload_digest == remote.lengthy.entry.payload_digest
    {
      ctx.discard_early_data(file_id);
      continue;
    }

    if remote.lengthy.entry.payload_len as usize <= SMALL_FILE_MAX {
      ctx.discard_early_data(file_id);
      ctx.remote_meta_map.insert(path.clone(), remote);
      pending_small_push_set.insert(path);
      continue;
    }

    queued_large_push.push_back((file_id, remote));
  }
  Ok(())
}

/// Opens up to `MAX_ACTIVE_LARGE_FILES` queued inbound large pushes using a
/// sliding window to stay well below process FD limits (`EMFILE`).
pub(crate) async fn pump_queued_large_pushes(
  ctx: &mut TransferCtx,
  handle: &MpShardHandle,
  ctrl_tx: u32,
  queued_large_push: &mut VecDeque<(u32, CatalogEntry)>,
  pending_sig_map: &mut HashMap<u32, PendingSig>,
  decompress_inflight: &mut HashSet<u64>,
) -> Result<()> {
  while ctx.active_dl_map.len() + pending_sig_map.len() < MAX_ACTIVE_LARGE_FILES {
    let Some((file_id, remote)) = queued_large_push.pop_front() else {
      break;
    };
    let path = &remote.lengthy.entry.path;
    if let Some(cur) = ctx.catalog.get(path)
      && !cur.tombstone
      && cur.lengthy.is_complete()
      && cur.lengthy.entry.payload_digest == remote.lengthy.entry.payload_digest
    {
      ctx.discard_early_data(file_id);
      continue;
    }
    let has_local_baseline = ctx.catalog.get(path).is_some_and(|e| {
      !e.tombstone
        && e.lengthy.is_complete()
        && e.lengthy.entry.payload_len as usize > SMALL_FILE_MAX
    });
    let req_id = ctx.alloc_req_id();
    let expected_root = remote.lengthy.entry.payload_digest;
    if has_local_baseline {
      pending_sig_map.insert(
        file_id,
        PendingSig {
          remote,
          stream_class: StreamClass::Highspeed,
        },
      );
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
    } else {
      let active = ctx.begin_full_download(file_id, &remote).await?;
      ctx.active_dl_map.insert(file_id, active);
      ctx.drain_early_data(file_id, decompress_inflight).await?;
      ctx
        .send_frame(
          handle,
          ctrl_tx,
          &SyncFrame::ChunkNeed {
            req_id,
            file_id,
            expected_root,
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
