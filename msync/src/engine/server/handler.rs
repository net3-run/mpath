use std::num::NonZeroU8;

use log::debug;
use mpath_core::StreamClass;
use mpath_link::AsyncLink;
use mpath_qio::{QioMpConn, SlabPage};

use crate::{
  Result,
  auth::{AuthSession, SeedPolicy, SyncAuth},
  catalog::CatalogEntry,
  chunk::SMALL_FILE_MAX,
  engine::common::{PooledTxReq, TransferCtx, TxScheduler, stream_for_class},
  model::{AreaSlice, Path as WillowPath, PayloadDigest, Summary},
  proto::{ChunkSelection, SyncFrame},
};

const RBSR_LEAF_MAX: u64 = 256;
const RBSR_BRANCH_FACTOR: NonZeroU8 = match NonZeroU8::new(16) {
  Some(k) => k,
  None => NonZeroU8::MIN,
};

pub(crate) struct ServerPeer<'a, L: AsyncLink<SlabPage> + 'static, A: SyncAuth> {
  pub conn: &'a QioMpConn<L>,
  pub ctrl_tx: u32,
  pub auth: &'a A,
  pub session: &'a AuthSession,
}

pub(crate) struct ChunkNeedReq {
  pub req_id: u32,
  pub file_id: u32,
  pub expected_root: PayloadDigest,
  pub stream_class: StreamClass,
  pub selection: ChunkSelection,
}

/// A `PackNeed` item whose catalog entry has grown past the small-file path.
pub(crate) struct PackNeedStale {
  pub file_id: u32,
  pub path: WillowPath,
  pub payload_len: u64,
}

async fn lookup_authorized_entry<L: AsyncLink<SlabPage> + 'static, A: SyncAuth>(
  ctx: &mut TransferCtx,
  peer: &ServerPeer<'_, L, A>,
  seed_policy: SeedPolicy,
  file_id: u32,
  expected_root: PayloadDigest,
) -> Result<Option<CatalogEntry>> {
  let handle = peer.conn.handle();
  let Some(path) = ctx.local_path_by_id(file_id).cloned() else {
    ctx
      .send_frame(
        handle,
        peer.ctrl_tx,
        &SyncFrame::ErrorMsg {
          code: 404,
          message: format!("unknown file_id: {file_id}"),
        },
      )
      .await?;
    return Ok(None);
  };
  if !peer.auth.can_read(peer.session, &path) {
    ctx
      .send_frame(
        handle,
        peer.ctrl_tx,
        &SyncFrame::ErrorMsg {
          code: 403,
          message: format!("read denied for {path}"),
        },
      )
      .await?;
    return Ok(None);
  }
  if !peer.auth.can_seed(peer.session, seed_policy) {
    ctx
      .send_frame(
        handle,
        peer.ctrl_tx,
        &SyncFrame::ErrorMsg {
          code: 403,
          message: "seeding disabled".to_owned(),
        },
      )
      .await?;
    return Ok(None);
  }
  let Some(entry) = ctx.catalog.get(&path).cloned() else {
    ctx
      .send_frame(
        handle,
        peer.ctrl_tx,
        &SyncFrame::ErrorMsg {
          code: 404,
          message: format!("not found: {path}"),
        },
      )
      .await?;
    return Ok(None);
  };
  if entry.tombstone
    || !entry.lengthy.is_complete()
    || entry.lengthy.entry.payload_digest != expected_root
  {
    ctx
      .send_frame(
        handle,
        peer.ctrl_tx,
        &SyncFrame::ErrorMsg {
          code: 404,
          message: format!("payload unavailable: {path}"),
        },
      )
      .await?;
    return Ok(None);
  }
  Ok(Some(entry))
}

pub(crate) async fn handle_rbsr_req<L: AsyncLink<SlabPage> + 'static, A: SyncAuth>(
  ctx: &mut TransferCtx,
  peer: &ServerPeer<'_, L, A>,
  req_id: u32,
  slice: &AreaSlice,
  summary: Summary,
) -> Result<()> {
  let handle = peer.conn.handle();
  let local_sum = ctx.catalog.summarise_slice(slice);
  if local_sum == summary {
    // A matching subtree summary proves byte-identical peer content. The
    // persistent baseline already carries converged digests, so skip the
    // per-entry sweep that previously degraded an unchanged 1M-file root to
    // 1M heap allocations on every RBSR round.
    ctx
      .send_frame(
        handle,
        peer.ctrl_tx,
        &SyncFrame::RbsrRangeResp {
          req_id,
          matched: true,
          subslice_li: Vec::new(),
        },
      )
      .await?;
  } else if local_sum.count <= RBSR_LEAF_MAX {
    send_slice_manifest(ctx, peer, slice, req_id).await?;
    ctx
      .send_frame(
        handle,
        peer.ctrl_tx,
        &SyncFrame::RbsrRangeResp {
          req_id,
          matched: false,
          subslice_li: Vec::new(),
        },
      )
      .await?;
  } else {
    let subslice_li = ctx.catalog.split_slice(slice, RBSR_BRANCH_FACTOR);
    if subslice_li.len() <= 1 {
      send_slice_manifest(ctx, peer, slice, req_id).await?;
      ctx
        .send_frame(
          handle,
          peer.ctrl_tx,
          &SyncFrame::RbsrRangeResp {
            req_id,
            matched: false,
            subslice_li: Vec::new(),
          },
        )
        .await?;
    } else {
      ctx
        .send_frame(
          handle,
          peer.ctrl_tx,
          &SyncFrame::RbsrRangeResp {
            req_id,
            matched: false,
            subslice_li,
          },
        )
        .await?;
    }
  }
  Ok(())
}

pub(crate) async fn handle_get_sig<L: AsyncLink<SlabPage> + 'static, A: SyncAuth>(
  ctx: &mut TransferCtx,
  peer: &ServerPeer<'_, L, A>,
  seed_policy: SeedPolicy,
  req_id: u32,
  file_id: u32,
  expected_root: PayloadDigest,
) -> Result<()> {
  debug!("server: GetSig req={req_id} file_id={file_id}");
  let Some(entry) = lookup_authorized_entry(ctx, peer, seed_policy, file_id, expected_root).await?
  else {
    return Ok(());
  };
  ctx
    .send_chunk_sig(peer.conn.handle(), peer.ctrl_tx, req_id, file_id, &entry)
    .await
}

pub(crate) async fn handle_pack_need<L: AsyncLink<SlabPage> + 'static, A: SyncAuth>(
  ctx: &mut TransferCtx,
  peer: &ServerPeer<'_, L, A>,
  seed_policy: SeedPolicy,
  stream_class: StreamClass,
  item_li: Vec<(u32, PayloadDigest)>,
  small_need_li: &mut Vec<(StreamClass, CatalogEntry)>,
) -> Result<Vec<PackNeedStale>> {
  let mut stale_li = Vec::new();
  for (file_id, expected_root) in item_li {
    let Some(entry) =
      lookup_authorized_entry(ctx, peer, seed_policy, file_id, expected_root).await?
    else {
      continue;
    };
    if entry.lengthy.entry.payload_len as usize <= SMALL_FILE_MAX {
      ctx.baseline.set(
        entry.lengthy.entry.path.as_rel().to_owned(),
        entry.lengthy.entry.payload_digest,
      );
      small_need_li.push((stream_class, entry));
    } else {
      stale_li.push(PackNeedStale {
        file_id,
        path: entry.lengthy.entry.path,
        payload_len: entry.lengthy.entry.payload_len,
      });
    }
  }
  Ok(stale_li)
}

pub(crate) async fn handle_chunk_need<L: AsyncLink<SlabPage> + 'static, A: SyncAuth>(
  ctx: &mut TransferCtx,
  peer: &ServerPeer<'_, L, A>,
  seed_policy: SeedPolicy,
  tx_sched: &mut TxScheduler,
  small_need_li: &mut Vec<(StreamClass, CatalogEntry)>,
  req: ChunkNeedReq,
) -> Result<bool> {
  let ChunkNeedReq {
    req_id,
    file_id,
    expected_root,
    stream_class,
    selection,
  } = req;
  debug!("server: ChunkNeed req={req_id} file_id={file_id}");
  let Some(entry) = lookup_authorized_entry(ctx, peer, seed_policy, file_id, expected_root).await?
  else {
    return Ok(false);
  };
  let rel = entry.lengthy.entry.path.as_rel();
  if entry.lengthy.entry.payload_len as usize <= SMALL_FILE_MAX {
    ctx
      .baseline
      .set(rel.to_owned(), entry.lengthy.entry.payload_digest);
    small_need_li.push((stream_class, entry));
    return Ok(true);
  }
  ctx
    .baseline
    .set(rel.to_owned(), entry.lengthy.entry.payload_digest);
  let mut index_li = selection.to_index_li();
  if selection.is_full_file() && !entry.chunk_li.is_empty() {
    index_li = (0..u32::try_from(entry.chunk_li.len()).unwrap_or(u32::MAX)).collect();
  } else if index_li.is_empty() {
    // An explicitly empty selection (empty `IndexList` / all-zero bitmask) must
    // not degrade into a whole-file retransmit.
    return Ok(false);
  }
  tx_sched.enqueue_pooled(PooledTxReq {
    req_id,
    file_id,
    stream_class,
    entry,
    index_li,
  });
  Ok(false)
}

async fn send_slice_manifest<L: AsyncLink<SlabPage> + 'static, A: SyncAuth>(
  ctx: &mut TransferCtx,
  peer: &ServerPeer<'_, L, A>,
  slice: &AreaSlice,
  base_batch_id: u32,
) -> Result<()> {
  let entry_li: Vec<CatalogEntry> = ctx
    .catalog
    .iter_slice(slice)
    .filter(|e| peer.auth.can_read(peer.session, &e.lengthy.entry.path))
    .cloned()
    .collect();
  let mut meta_li = Vec::with_capacity(entry_li.len());
  for entry in entry_li {
    let file_id = ctx.alloc_local_file_id(&entry.lengthy.entry.path);
    meta_li.push(entry.to_sync_meta(file_id));
  }
  ctx
    .send_manifest_batch_li(peer.conn.handle(), peer.ctrl_tx, &meta_li, base_batch_id)
    .await
}

pub(crate) fn queue_small_need(
  tx_sched: &mut TxScheduler,
  high_tx: u32,
  smooth_tx: u32,
  small_need_li: Vec<(StreamClass, CatalogEntry)>,
) {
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
    let stream = stream_for_class(high_tx, smooth_tx, StreamClass::Highspeed);
    tx_sched.enqueue_small_li(stream, &high_li);
  }
  if !smooth_li.is_empty() {
    let stream = stream_for_class(high_tx, smooth_tx, StreamClass::Smooth);
    tx_sched.enqueue_small_li(stream, &smooth_li);
  }
}
