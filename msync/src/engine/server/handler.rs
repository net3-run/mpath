use std::num::NonZeroU8;

use ihash::HashMap;
use log::debug;
use mpath_compio::MpShardHandle;
use mpath_core::StreamClass;

use crate::{
  Result,
  auth::{AuthSession, SeedPolicy, SyncAuth},
  catalog::CatalogEntry,
  chunk::SMALL_FILE_MAX,
  engine::common::{TransferCtx, stream_for_class},
  model::{AreaSlice, Path as WillowPath, PayloadDigest, Summary},
  proto::{ChunkSelection, SyncEntryMeta, SyncFrame},
  space::willow_to_rel_path,
};

const RBSR_LEAF_MAX: u64 = 64;
const RBSR_BRANCH_FACTOR: NonZeroU8 = match NonZeroU8::new(4) {
  Some(k) => k,
  None => NonZeroU8::MIN,
};

pub(crate) struct ServerPeer<'a, A: SyncAuth> {
  pub handle: &'a MpShardHandle,
  pub ctrl_tx: u32,
  pub auth: &'a A,
  pub session: &'a AuthSession,
}

pub(crate) struct ChunkNeedReq {
  pub req_id: u32,
  pub path: WillowPath,
  pub expected_root: PayloadDigest,
  pub stream_class: StreamClass,
  pub selection: ChunkSelection,
}

pub(crate) async fn handle_rbsr_req<A: SyncAuth>(
  ctx: &mut TransferCtx,
  peer: &ServerPeer<'_, A>,
  req_id: u32,
  slice: &AreaSlice,
  summary: Summary,
) -> Result<()> {
  let local_sum = ctx.catalog.summarise_slice(slice);
  if local_sum == summary {
    for entry in ctx.catalog.iter_slice(slice) {
      if !entry.tombstone && entry.lengthy.is_complete() {
        let rel = willow_to_rel_path(&entry.lengthy.entry.path);
        ctx.baseline.set(rel, entry.lengthy.entry.payload_digest);
      }
    }
    ctx
      .send_frame(
        peer.handle,
        peer.ctrl_tx,
        &SyncFrame::RbsrRangeResp {
          req_id,
          matched: true,
          subslice_li: Vec::new(),
          leaf_entry_li: Vec::new(),
        },
      )
      .await?;
  } else if local_sum.count <= RBSR_LEAF_MAX {
    send_slice_manifest(ctx, peer, slice, req_id).await?;
    ctx
      .send_frame(
        peer.handle,
        peer.ctrl_tx,
        &SyncFrame::RbsrRangeResp {
          req_id,
          matched: false,
          subslice_li: Vec::new(),
          leaf_entry_li: Vec::new(),
        },
      )
      .await?;
  } else {
    let subslice_li = ctx.catalog.split_slice(slice, RBSR_BRANCH_FACTOR);
    if subslice_li.len() <= 1 {
      send_slice_manifest(ctx, peer, slice, req_id).await?;
      ctx
        .send_frame(
          peer.handle,
          peer.ctrl_tx,
          &SyncFrame::RbsrRangeResp {
            req_id,
            matched: false,
            subslice_li: Vec::new(),
            leaf_entry_li: Vec::new(),
          },
        )
        .await?;
    } else {
      ctx
        .send_frame(
          peer.handle,
          peer.ctrl_tx,
          &SyncFrame::RbsrRangeResp {
            req_id,
            matched: false,
            subslice_li,
            leaf_entry_li: Vec::new(),
          },
        )
        .await?;
    }
  }
  Ok(())
}

pub(crate) async fn handle_fetch_meta_req<A: SyncAuth>(
  ctx: &mut TransferCtx,
  peer: &ServerPeer<'_, A>,
  req_id: u32,
  path_prefix: &WillowPath,
) -> Result<()> {
  let meta_li: Vec<SyncEntryMeta> = ctx
    .catalog
    .iter_prefix(path_prefix)
    .filter(|e| peer.auth.can_read(peer.session, &e.lengthy.entry.path))
    .map(|e| e.to_sync_meta())
    .collect();
  let entry_cnt = meta_li.len() as u64;
  let total_byte_cnt: u64 = meta_li
    .iter()
    .filter(|m| !m.tombstone)
    .map(|m| m.lengthy.entry.payload_len)
    .sum();
  ctx
    .send_manifest_batch_li(peer.handle, peer.ctrl_tx, &meta_li, req_id)
    .await?;
  ctx
    .send_frame(
      peer.handle,
      peer.ctrl_tx,
      &SyncFrame::FetchMetaDone {
        req_id,
        entry_cnt,
        total_byte_cnt,
      },
    )
    .await
}

pub(crate) async fn handle_chunk_need<A: SyncAuth>(
  ctx: &mut TransferCtx,
  peer: &ServerPeer<'_, A>,
  seed_policy: SeedPolicy,
  req_stream_map: &mut HashMap<u32, u32>,
  small_need_li: &mut Vec<(StreamClass, CatalogEntry)>,
  req: ChunkNeedReq,
) -> Result<bool> {
  let ChunkNeedReq {
    req_id,
    path,
    expected_root,
    stream_class,
    selection,
  } = req;
  debug!("server: ChunkNeed req={req_id} path={path}");
  if !peer.auth.can_read(peer.session, &path) {
    ctx
      .send_frame(
        peer.handle,
        peer.ctrl_tx,
        &SyncFrame::ErrorMsg {
          code: 403,
          message: format!("read denied for {path}"),
        },
      )
      .await?;
    return Ok(false);
  }
  if !peer.auth.can_seed(peer.session, seed_policy) {
    ctx
      .send_frame(
        peer.handle,
        peer.ctrl_tx,
        &SyncFrame::ErrorMsg {
          code: 403,
          message: "seeding disabled".to_owned(),
        },
      )
      .await?;
    return Ok(false);
  }
  let Some(entry) = ctx.catalog.get(&path).cloned() else {
    ctx
      .send_frame(
        peer.handle,
        peer.ctrl_tx,
        &SyncFrame::ErrorMsg {
          code: 404,
          message: format!("not found: {path}"),
        },
      )
      .await?;
    return Ok(false);
  };
  if entry.tombstone
    || !entry.lengthy.is_complete()
    || entry.lengthy.entry.payload_digest != expected_root
  {
    ctx
      .send_frame(
        peer.handle,
        peer.ctrl_tx,
        &SyncFrame::ErrorMsg {
          code: 404,
          message: format!("payload unavailable: {path}"),
        },
      )
      .await?;
    return Ok(false);
  }
  if entry.lengthy.entry.payload_len as usize <= SMALL_FILE_MAX {
    ctx.baseline.set(
      willow_to_rel_path(&path),
      entry.lengthy.entry.payload_digest,
    );
    small_need_li.push((stream_class, entry));
    return Ok(true);
  }
  ctx.baseline.set(
    willow_to_rel_path(&path),
    entry.lengthy.entry.payload_digest,
  );
  let out_stream = match req_stream_map.get(&req_id) {
    Some(&s) => s,
    None => {
      let s = peer.handle.open_stream(stream_class, false).await?;
      req_stream_map.insert(req_id, s);
      s
    }
  };
  let mut index_li = selection.to_index_li();
  if index_li.is_empty() && !entry.chunk_li.is_empty() {
    index_li = (0..u32::try_from(entry.chunk_li.len()).unwrap_or(u32::MAX)).collect();
  }
  ctx
    .stream_file_chunk_li(peer.handle, out_stream, req_id, &entry, &index_li)
    .await?;
  Ok(false)
}

async fn send_slice_manifest<A: SyncAuth>(
  ctx: &mut TransferCtx,
  peer: &ServerPeer<'_, A>,
  slice: &AreaSlice,
  base_batch_id: u32,
) -> Result<()> {
  let meta_li: Vec<SyncEntryMeta> = ctx
    .catalog
    .iter_slice(slice)
    .filter(|e| peer.auth.can_read(peer.session, &e.lengthy.entry.path))
    .map(|e| e.to_sync_meta())
    .collect();
  ctx
    .send_manifest_batch_li(peer.handle, peer.ctrl_tx, &meta_li, base_batch_id)
    .await
}

pub(crate) async fn flush_small_need(
  ctx: &mut TransferCtx,
  handle: &MpShardHandle,
  high_tx: u32,
  smooth_tx: u32,
  small_need_li: Vec<(StreamClass, CatalogEntry)>,
  next_batch_id: &mut u32,
) -> Result<()> {
  let mut high_li = Vec::new();
  let mut smooth_li = Vec::new();
  for (class, entry) in small_need_li {
    if class == StreamClass::Smooth {
      smooth_li.push(entry);
    } else {
      high_li.push(entry);
    }
  }
  if !high_li.is_empty() {
    let start_id = *next_batch_id;
    *next_batch_id = next_batch_id.wrapping_add(16);
    let stream = stream_for_class(high_tx, smooth_tx, StreamClass::Highspeed);
    ctx
      .stream_small_pack_batch_li(handle, stream, &high_li, start_id)
      .await?;
  }
  if !smooth_li.is_empty() {
    let start_id = *next_batch_id;
    *next_batch_id = next_batch_id.wrapping_add(16);
    let stream = stream_for_class(high_tx, smooth_tx, StreamClass::Smooth);
    ctx
      .stream_small_pack_batch_li(handle, stream, &smooth_li, start_id)
      .await?;
  }
  Ok(())
}
