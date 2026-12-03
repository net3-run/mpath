use bytes::Bytes;
use ihash::HashSet;

use crate::{
  Error, Result,
  catalog::CatalogEntry,
  chunk::{
    SMALL_FILE_MAX, chunk_file_streaming_with_buf_and_avg, verify_chunk_digest,
    verify_file_blake3_with_buf,
  },
  ignore::{IgnoreFilter, is_reserved_rel},
  model::{Entry, Path as WillowPath, PayloadDigest, SubspaceId, Timestamp},
  pipeline::{ComputeOutput, ComputeTask},
  slab::{
    CompressPlan, CompressTelemetry, Compressor, DECODE_LIMIT_MAX, PACK_BATCH_MAX, PackBatch,
    PackBatchEntry, WorkerCodec, compress_owned_with_plan,
  },
  space::BaselineMap,
};

pub(super) type PackedFrame = (u32, u8, u32, Bytes);

pub(crate) fn execute_task(
  task: ComputeTask,
  plan: CompressPlan,
  codec: &mut WorkerCodec,
  small_buf: &mut Vec<u8>,
  chunk_buf: &mut Vec<u8>,
  verify_buf: &mut Vec<u8>,
) -> (ComputeOutput, Vec<CompressTelemetry>) {
  match task {
    ComputeTask::ChunkFile {
      job_id,
      idx,
      path,
      avg_len,
    } => (
      ComputeOutput::ChunkFile {
        job_id,
        idx,
        result: chunk_file_streaming_with_buf_and_avg(&path, avg_len, small_buf, chunk_buf),
      },
      Vec::new(),
    ),
    ComputeTask::CompressChunk {
      job_id,
      req_id,
      file_id,
      chunk_index,
      offset,
      digest,
      raw,
    } => {
      let raw_len = u32::try_from(raw.len()).unwrap_or(u32::MAX);
      let ((kind, out), tel_opt) = compress_owned_with_plan(raw, plan, codec);
      (
        ComputeOutput::CompressChunk {
          job_id,
          req_id,
          file_id,
          chunk_index,
          offset,
          raw_len,
          digest,
          comp_type: kind as u8,
          payload: Bytes::from(out),
        },
        tel_opt.into_iter().collect(),
      )
    }
    ComputeTask::DecompressChunk {
      job_id,
      req_id,
      file_id,
      chunk_index,
      offset,
      raw_len,
      expected_digest,
      comp_type,
      payload,
    } => {
      let result =
        Compressor::decode_payload(comp_type, payload, DECODE_LIMIT_MAX).and_then(|raw| {
          if raw.len() != raw_len as usize {
            return Err(Error::DigestMismatch);
          }
          verify_chunk_digest(&raw, &expected_digest)?;
          Ok(raw)
        });
      (
        ComputeOutput::DecompressChunk {
          job_id,
          req_id,
          file_id,
          chunk_index,
          offset,
          raw_len,
          chunk_digest: expected_digest,
          result,
        },
        Vec::new(),
      )
    }
    ComputeTask::CompressBlob { job_id, tag, raw } => {
      let raw_len = u32::try_from(raw.len()).unwrap_or(u32::MAX);
      let ((kind, out), tel_opt) = compress_owned_with_plan(raw, plan, codec);
      (
        ComputeOutput::CompressBlob {
          job_id,
          tag,
          comp_type: kind as u8,
          raw_len,
          payload: Bytes::from(out),
        },
        tel_opt.into_iter().collect(),
      )
    }
    ComputeTask::DecompressBlob {
      job_id,
      tag,
      comp_type,
      payload,
      max_len,
    } => {
      let result = Compressor::decode_payload(comp_type, payload, max_len);
      (
        ComputeOutput::DecompressBlob {
          job_id,
          tag,
          result,
        },
        Vec::new(),
      )
    }
    ComputeTask::PackSmallBatch {
      job_id,
      batch_id,
      item_li,
    } => {
      let mut tel_li = Vec::new();
      let result = pack_batch_worker(batch_id, item_li, plan, codec, &mut tel_li);
      (ComputeOutput::PackSmallBatch { job_id, result }, tel_li)
    }
    ComputeTask::UnpackSmallBatch {
      job_id,
      batch_id,
      comp_type,
      payload,
    } => {
      let result = unpack_batch_worker(comp_type, payload);
      (
        ComputeOutput::UnpackSmallBatch {
          job_id,
          batch_id,
          result,
        },
        Vec::new(),
      )
    }
    ComputeTask::VerifyFileBlake3 {
      job_id,
      path,
      expected_root,
    } => (
      ComputeOutput::VerifyFileBlake3 {
        job_id,
        result: verify_file_blake3_with_buf(&path, expected_root, verify_buf),
      },
      Vec::new(),
    ),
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

fn pack_batch_worker(
  base_batch_id: u32,
  item_li: Vec<(String, u64, PayloadDigest, Bytes)>,
  plan: CompressPlan,
  codec: &mut WorkerCodec,
  tel_li: &mut Vec<CompressTelemetry>,
) -> Result<Vec<PackedFrame>> {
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
      frame_li.push(compress_pack_raw(next_id, raw, plan, codec, tel_li));
      next_id = next_id.wrapping_add(1);
      start = idx;
      est_len = 16;
    }
    est_len += item_overhead;
  }
  if start < item_li.len() {
    let raw = PackBatch::encode_item_li_owned(&item_li[start..])?;
    frame_li.push(compress_pack_raw(next_id, raw, plan, codec, tel_li));
  }
  Ok(frame_li)
}

fn compress_pack_raw(
  batch_id: u32,
  raw: Vec<u8>,
  plan: CompressPlan,
  codec: &mut WorkerCodec,
  tel_li: &mut Vec<CompressTelemetry>,
) -> PackedFrame {
  let raw_len = u32::try_from(raw.len()).unwrap_or(u32::MAX);
  let ((kind, encoded), tel_opt) = compress_owned_with_plan(raw, plan, codec);
  if let Some(tel) = tel_opt {
    tel_li.push(tel);
  }
  (batch_id, kind as u8, raw_len, Bytes::from(encoded))
}

fn unpack_batch_worker(comp_type: u8, payload: Bytes) -> Result<Vec<(PackBatchEntry, Bytes)>> {
  let raw = Compressor::decode_payload(comp_type, payload, DECODE_LIMIT_MAX)?;
  let batch = PackBatch::from_bytes_owned(raw)?;
  batch.into_unpack()
}
