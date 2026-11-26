use std::path::Path as FsPath;

use bytes::Bytes;
use ihash::HashSet;

use crate::{
  Error, Result,
  catalog::CatalogEntry,
  chunk::{SMALL_FILE_MAX, chunk_file_streaming_with_buf, verify_chunk_digest, verify_file_root},
  ignore::{IgnoreConfig, IgnoreFilter, ScannedFile, is_reserved_rel},
  model::{Entry, Path as WillowPath, PayloadDigest, SubspaceId, Timestamp},
  pipeline::{ComputeOutput, ComputeTask},
  slab::{Compressor, DECODE_LIMIT_MAX, PACK_BATCH_MAX, PackBatch, PackBatchEntry},
  space::BaselineMap,
};

pub(crate) fn execute_task(
  task: ComputeTask,
  compressor: &mut Compressor,
  small_buf: &mut Vec<u8>,
  speed_bps: u64,
  fast_only: bool,
) -> ComputeOutput {
  match task {
    ComputeTask::WalkTree {
      job_id,
      root,
      subdir,
      ignore_cfg,
    } => ComputeOutput::WalkTree {
      job_id,
      result: walk_tree_worker(&root, subdir.as_ref(), ignore_cfg),
    },
    ComputeTask::ChunkFile { job_id, idx, path } => ComputeOutput::ChunkFile {
      job_id,
      idx,
      result: chunk_file_streaming_with_buf(&path, small_buf),
    },
    ComputeTask::CompressChunk {
      job_id,
      req_id,
      path,
      chunk_index,
      offset,
      digest,
      raw,
    } => {
      let raw_len = u32::try_from(raw.len()).unwrap_or(u32::MAX);
      let (kind, out) = compressor.encode_owned_bounded(raw, speed_bps, fast_only);
      ComputeOutput::CompressChunk {
        job_id,
        req_id,
        path,
        chunk_index,
        offset,
        raw_len,
        digest,
        comp_type: kind as u8,
        payload: Bytes::from(out),
      }
    }
    ComputeTask::DecompressChunk {
      job_id,
      req_id,
      path,
      chunk_index,
      offset,
      expected_digest,
      comp_type,
      payload,
    } => {
      let result =
        Compressor::decode_payload(comp_type, payload, DECODE_LIMIT_MAX).and_then(|raw| {
          verify_chunk_digest(&raw, &expected_digest)?;
          Ok(raw)
        });
      ComputeOutput::DecompressChunk {
        job_id,
        req_id,
        path,
        chunk_index,
        offset,
        result,
      }
    }
    ComputeTask::CompressBlob { job_id, tag, raw } => {
      let raw_len = u32::try_from(raw.len()).unwrap_or(u32::MAX);
      let (kind, out) = compressor.encode_owned_bounded(raw, speed_bps, fast_only);
      ComputeOutput::CompressBlob {
        job_id,
        tag,
        comp_type: kind as u8,
        raw_len,
        payload: Bytes::from(out),
      }
    }
    ComputeTask::DecompressBlob {
      job_id,
      tag,
      comp_type,
      payload,
      max_len,
    } => {
      let result = Compressor::decode_payload(comp_type, payload, max_len);
      ComputeOutput::DecompressBlob {
        job_id,
        tag,
        result,
      }
    }
    ComputeTask::PackSmallBatch {
      job_id,
      batch_id,
      item_li,
    } => {
      let result = pack_batch_worker(batch_id, item_li, compressor, speed_bps, fast_only);
      ComputeOutput::PackSmallBatch { job_id, result }
    }
    ComputeTask::UnpackSmallBatch {
      job_id,
      batch_id,
      comp_type,
      payload,
    } => {
      let result = unpack_batch_worker(comp_type, payload);
      ComputeOutput::UnpackSmallBatch {
        job_id,
        batch_id,
        result,
      }
    }
    ComputeTask::VerifyFileRoot {
      job_id,
      path,
      expected_root,
    } => {
      let result = verify_file_root(&path, expected_root);
      ComputeOutput::VerifyFileRoot { job_id, result }
    }
  }
}

/// Computes deletion tombstones for paths present in `baseline` (inside `subdir`
/// and not ignored) that were absent from `seen_rel`.
#[must_use]
pub fn apply_baseline_delete(
  filter: &IgnoreFilter,
  subdir: Option<&WillowPath>,
  baseline: &BaselineMap,
  seen_rel: &HashSet<String>,
  subspace: SubspaceId,
  ts_ns: u64,
) -> Vec<CatalogEntry> {
  let mut tombstone_li = Vec::new();
  for rel in baseline.path_li() {
    if seen_rel.contains(rel) || is_reserved_rel(rel) || filter.is_ignored(rel, false) {
      continue;
    }
    let Ok(willow_path) = WillowPath::parse(rel) else {
      continue;
    };
    if let Some(prefix) = subdir
      && !prefix.is_prefix_of(&willow_path)
    {
      continue;
    }
    let entry = Entry::new(
      subspace,
      willow_path,
      Timestamp::new(ts_ns),
      0,
      PayloadDigest::ZERO,
    );
    tombstone_li.push(CatalogEntry::tombstone_entry(entry));
  }
  tombstone_li
}

/// Walks `root` (or `subdir`) and returns discovered files paired with the
/// preloaded [`IgnoreFilter`] without hashing file contents yet.
fn walk_tree_worker(
  root: &FsPath,
  subdir: Option<&WillowPath>,
  ignore_cfg: IgnoreConfig,
) -> Result<(Vec<ScannedFile>, IgnoreFilter)> {
  let mut filter = IgnoreFilter::new(root, ignore_cfg)?;
  filter.preload_gitignore(subdir);
  let scanned_li = filter.walk(subdir)?;
  Ok((scanned_li, filter))
}

fn pack_batch_worker(
  base_batch_id: u32,
  item_li: Vec<(String, u64, PayloadDigest, Bytes)>,
  compressor: &mut Compressor,
  speed_bps: u64,
  fast_only: bool,
) -> Result<Vec<(u32, u8, u32, Bytes)>> {
  let mut frame_li = Vec::new();
  let mut next_id = base_batch_id;
  let mut start = 0usize;
  let mut est_len = 16usize;
  for (idx, (rel_path, _, _, data)) in item_li.iter().enumerate() {
    if data.len() > SMALL_FILE_MAX {
      return Err(Error::PackBatchOverflow);
    }
    let item_overhead = 64 + rel_path.len() + data.len();
    if idx > start && est_len + item_overhead > PACK_BATCH_MAX {
      let raw = PackBatch::encode_item_li_owned(&item_li[start..idx])?;
      frame_li.push(compress_pack_raw(
        next_id, raw, compressor, speed_bps, fast_only,
      ));
      next_id = next_id.wrapping_add(1);
      start = idx;
      est_len = 16;
    }
    est_len += item_overhead;
  }
  if start < item_li.len() {
    let raw = PackBatch::encode_item_li_owned(&item_li[start..])?;
    frame_li.push(compress_pack_raw(
      next_id, raw, compressor, speed_bps, fast_only,
    ));
  }
  Ok(frame_li)
}

fn compress_pack_raw(
  batch_id: u32,
  raw: Vec<u8>,
  compressor: &mut Compressor,
  speed_bps: u64,
  fast_only: bool,
) -> (u32, u8, u32, Bytes) {
  let raw_len = u32::try_from(raw.len()).unwrap_or(u32::MAX);
  let (kind, encoded) = compressor.encode_owned_bounded(raw, speed_bps, fast_only);
  (batch_id, kind as u8, raw_len, Bytes::from(encoded))
}

fn unpack_batch_worker(comp_type: u8, payload: Bytes) -> Result<Vec<(PackBatchEntry, Bytes)>> {
  let raw = Compressor::decode_payload(comp_type, payload, DECODE_LIMIT_MAX)?;
  let batch = PackBatch::from_bytes_owned(raw)?;
  batch.into_unpack()
}
