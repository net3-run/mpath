use std::{
  path::Path as FsPath,
  sync::{
    Arc,
    atomic::{AtomicU64, AtomicUsize, Ordering},
  },
  thread,
};

use bytes::Bytes;
use ihash::HashSet;

use crate::{
  Error, Result,
  catalog::CatalogEntry,
  chunk::{
    ChunkCache, ChunkMeta, FileChunkIndex, SMALL_FILE_MAX, build_delta_plan,
    chunk_file_streaming_with_buf, empty_chunk_li, verify_chunk_digest, verify_file_root,
  },
  ignore::{IgnoreConfig, IgnoreFilter, is_reserved_rel},
  model::{Entry, Path as WillowPath, PayloadDigest, SubspaceId, Timestamp},
  pipeline::{ComputeOutput, ComputeTask, LocalIndexedEntry},
  slab::{Compressor, DECODE_LIMIT_MAX, PACK_BATCH_MAX, PackBatch, PackBatchEntry},
  space::BaselineMap,
};

/// A scanned file joined with its freshly computed chunk index: scan slot, root digest, chunks.
type HashedFile = (usize, PayloadDigest, Arc<[ChunkMeta]>);

pub(crate) fn execute_task(
  task: ComputeTask,
  compressor: &mut Compressor,
  net_speed: &AtomicU64,
  in_flight: &AtomicUsize,
  worker_cnt: usize,
) -> ComputeOutput {
  let speed_bps = net_speed.load(Ordering::Relaxed);
  let fast_only = in_flight.load(Ordering::Acquire) >= worker_cnt.saturating_mul(2);
  match task {
    ComputeTask::ScanTree {
      job_id,
      root,
      subdir,
      ignore_cfg,
      subspace,
      cache,
    } => {
      let (cache, result) = scan_tree_worker(
        &root,
        subdir.as_ref(),
        ignore_cfg,
        subspace,
        cache,
        worker_cnt,
      );
      ComputeOutput::ScanTree {
        job_id,
        cache,
        result,
      }
    }
    ComputeTask::BaselineDelete {
      job_id,
      filter,
      subdir,
      baseline,
      seen_rel,
      subspace,
      ts_ns,
    } => {
      let tombstone_li = apply_baseline_delete(
        &filter,
        subdir.as_ref(),
        &baseline,
        &seen_rel,
        subspace,
        ts_ns,
      );
      ComputeOutput::BaselineDelete {
        job_id,
        tombstone_li,
      }
    }
    ComputeTask::BuildDelta {
      job_id,
      rel_path,
      remote_chunk_li,
      local_chunk_li,
    } => {
      let plan = build_delta_plan(&remote_chunk_li, &local_chunk_li);
      ComputeOutput::BuildDelta {
        job_id,
        rel_path,
        plan,
      }
    }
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

/// Scans the local tree, always returning the (possibly updated) cache so the
/// caller can restore it even when the scan fails.
fn scan_tree_worker(
  root: &FsPath,
  subdir: Option<&WillowPath>,
  ignore_cfg: IgnoreConfig,
  subspace: SubspaceId,
  mut cache: ChunkCache,
  worker_cnt: usize,
) -> (ChunkCache, Result<(Vec<LocalIndexedEntry>, IgnoreFilter)>) {
  let result = scan_tree_inner(root, subdir, ignore_cfg, subspace, &mut cache, worker_cnt);
  (cache, result)
}

fn scan_tree_inner(
  root: &FsPath,
  subdir: Option<&WillowPath>,
  ignore_cfg: IgnoreConfig,
  subspace: SubspaceId,
  cache: &mut ChunkCache,
  worker_cnt: usize,
) -> Result<(Vec<LocalIndexedEntry>, IgnoreFilter)> {
  const PARALLEL_HASH_MIN_CNT: usize = 32;
  const PARALLEL_HASH_THREADS_MAX: usize = 4;

  let mut filter = IgnoreFilter::new(root, ignore_cfg)?;
  filter.preload_gitignore(subdir);
  let scanned_li = filter.walk(subdir)?;
  let mut slot_li: Vec<Option<(PayloadDigest, Arc<[ChunkMeta]>)>> = vec![None; scanned_li.len()];
  let mut miss_idx_li = Vec::new();
  for (idx, file) in scanned_li.iter().enumerate() {
    if let Some(cached) = cache.get_if_fresh(&file.rel_path, file.mtime_ns, file.size) {
      slot_li[idx] = Some((cached.root_digest, Arc::clone(&cached.chunk_li)));
    } else {
      miss_idx_li.push(idx);
    }
  }

  let scan_threads = worker_cnt.min(PARALLEL_HASH_THREADS_MAX);
  let hashed_li: Vec<HashedFile> = if miss_idx_li.len() > PARALLEL_HASH_MIN_CNT && scan_threads > 1
  {
    let chunk_cnt = miss_idx_li.len().div_ceil(scan_threads);
    thread::scope(|scope| -> Result<Vec<HashedFile>> {
      let mut handle_li = Vec::with_capacity(scan_threads);
      for slice in miss_idx_li.chunks(chunk_cnt) {
        let scanned_ref = &scanned_li;
        handle_li.push(scope.spawn(move || {
          let mut part = Vec::with_capacity(slice.len());
          let mut small_buf = Vec::with_capacity(SMALL_FILE_MAX);
          for &idx in slice {
            let (digest, chunk_li) =
              chunk_file_streaming_with_buf(&scanned_ref[idx].abs_path, &mut small_buf)?;
            part.push((idx, digest, chunk_li));
          }
          Result::Ok(part)
        }));
      }
      let mut merged = Vec::with_capacity(miss_idx_li.len());
      for handle in handle_li {
        let part = handle.join().map_err(|_| Error::ChannelClosed)??;
        merged.extend(part);
      }
      Ok(merged)
    })?
  } else {
    let mut part = Vec::with_capacity(miss_idx_li.len());
    let mut small_buf = Vec::with_capacity(SMALL_FILE_MAX);
    for idx in miss_idx_li {
      let (digest, chunk_li) =
        chunk_file_streaming_with_buf(&scanned_li[idx].abs_path, &mut small_buf)?;
      part.push((idx, digest, chunk_li));
    }
    part
  };

  for (idx, digest, chunk_li) in hashed_li {
    let file = &scanned_li[idx];
    cache.upsert(
      file.rel_path.clone(),
      FileChunkIndex {
        mtime_ns: file.mtime_ns,
        size: file.size,
        root_digest: digest,
        chunk_li: Arc::clone(&chunk_li),
      },
    );
    slot_li[idx] = Some((digest, chunk_li));
  }

  let mut out = Vec::with_capacity(scanned_li.len());
  for (file, hash_opt) in scanned_li.into_iter().zip(slot_li) {
    let (root_digest, chunk_li) =
      hash_opt.unwrap_or_else(|| (PayloadDigest::ZERO, empty_chunk_li()));
    let entry = Entry::new(
      subspace,
      file.willow_path,
      Timestamp::new(file.mtime_ns),
      file.size,
      root_digest,
    );
    out.push(LocalIndexedEntry {
      rel_path: file.rel_path,
      entry: CatalogEntry::live(entry, file.size, chunk_li),
      mtime_ns: file.mtime_ns,
    });
  }
  Ok((out, filter))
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
