use std::{collections::VecDeque, mem, rc::Rc};

use bytes::Bytes;
use hio::fs::{Advise, metadata as fs_metadata, open_opt};
use ihash::{HashMap, HashSet, HashSetExt};
use log::trace;
use mpath_hio::{HioMpConn, MpShardHandle, SlabPage};
use mpath_link::AsyncLink;

/// Files at or above this size get a sequential-access hint on the sender.
const LARGE_FILE_ADVISE_MIN: u64 = 8 * 1024 * 1024;

use crate::{
  Error, Result,
  auth::{AuthSession, SyncAuth},
  catalog::CatalogEntry,
  chunk::{
    ChunkMeta, FileChunkIndex, SMALL_FILE_MAX, build_delta_plan, empty_chunk_li, rc_chunk_li,
  },
  engine::common::{InboundChunkSig, PendingSig, TransferCtx, random_nonce},
  model::{Entry, Path as WillowPath, PayloadDigest, SubspaceId, Timestamp},
  pipeline::{
    ComputeOutput, ComputeTask, async_read_file_batch, async_read_slice_file,
    async_write_atomic_batch, is_valid_sync_rel,
  },
  proto::{ChunkSelection, SyncFrame, decode_chunk_list, encode_chunk_list},
  slab::{DECODE_LIMIT_MAX, PackBatchEntry},
  space::rel_to_fs_path,
};

const MAX_GROUP_BYTES: usize = 512 * 1024;
const MAX_GROUP_FILE_CNT: usize = 256;

/// Partitions valid small-file entries into <= 512 KiB / <= 256-file super-slab groups.
pub(crate) fn group_small_entry_li(entry_li: &[CatalogEntry]) -> Vec<Vec<CatalogEntry>> {
  let mut group_li = Vec::new();
  let mut pending_li = Vec::new();
  let mut acc_len = 0usize;
  for item in entry_li {
    if item.tombstone || item.lengthy.entry.payload_len as usize > SMALL_FILE_MAX {
      continue;
    }
    let rel_len = item.lengthy.entry.path.as_rel().len();
    let est_len = item.lengthy.entry.payload_len as usize + rel_len + 64;
    if !pending_li.is_empty()
      && (acc_len + est_len > MAX_GROUP_BYTES || pending_li.len() >= MAX_GROUP_FILE_CNT)
    {
      group_li.push(mem::take(&mut pending_li));
      acc_len = 0;
    }
    acc_len += est_len;
    pending_li.push(item.clone());
  }
  if !pending_li.is_empty() {
    group_li.push(pending_li);
  }
  group_li
}

struct PendingSmallFile {
  rel: String,
  mtime_ns: u64,
  digest: PayloadDigest,
  len: u64,
}

/// Outcome of applying an already-unpacked small-file pack batch.
pub(crate) enum PackApply {
  /// Every entry matched expected metadata and was written atomically.
  Applied(Vec<WillowPath>),
  /// At least one entry's manifest has not arrived yet; keep the unpacked batch.
  PendingManifest,
}

mod pack;
mod single;
