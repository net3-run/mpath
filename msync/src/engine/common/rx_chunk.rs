use std::{rc::Rc, time::Instant};

use bytes::Bytes;
use ihash::HashSet;

use crate::{
  Error, Result,
  catalog::CatalogEntry,
  chunk::{ChunkMeta, FileChunkIndex, rc_chunk_li},
  engine::common::{
    DownloadChunks, EarlyDataFrame, FinalizeReq, MAX_EAGER_PUSH_BYTES, MAX_RX_PIPELINE, TransferCtx,
  },
  model::Path as WillowPath,
  pipeline::{ComputeOutput, ComputeTask, async_remove_optional, async_write_chunk},
  slab::DECODE_LIMIT_MAX,
};

const MAX_EARLY_DATA_BYTES: usize = MAX_EAGER_PUSH_BYTES;
/// Upper bound on buffered early frames (a 0-byte frame flood must not OOM).
const MAX_EARLY_FRAME_CNT: usize = 4096;

/// Cached byte offset of chunk `idx`, or a protocol error when the peer names
/// a chunk outside the advertised signature.
#[inline]
fn chunk_offset_at(offset_li: &[u64], idx: u32) -> Result<u64> {
  offset_li.get(idx as usize).copied().ok_or(Error::Protocol)
}

impl TransferCtx {
  async fn submit_active_frame(
    &mut self,
    file_id: u32,
    frame: EarlyDataFrame,
  ) -> Result<Option<u64>> {
    let Some(active) = self.active_dl_map.get_mut(&file_id) else {
      return Ok(None);
    };
    let is_fresh = match &active.chunks {
      DownloadChunks::Indexed {
        chunk_li,
        offset_li,
        missing_idx_set,
      } => {
        let Some(meta) = chunk_li.get(frame.chunk_index as usize) else {
          return Err(Error::Protocol);
        };
        let expect_off = chunk_offset_at(offset_li, frame.chunk_index)?;
        if expect_off != frame.offset
          || meta.len != frame.raw_len
          || meta.digest != frame.chunk_digest
        {
          return Err(Error::DigestMismatch);
        }
        missing_idx_set.contains(&frame.chunk_index)
      }
      DownloadChunks::FullStream {
        received_idx_set, ..
      } => {
        if frame.raw_len == 0
          || frame.raw_len as usize > DECODE_LIMIT_MAX
          || frame
            .offset
            .checked_add(u64::from(frame.raw_len))
            .is_none_or(|end| end > active.entry.payload_len)
        {
          return Err(Error::DigestMismatch);
        }
        !received_idx_set.contains(&frame.chunk_index)
      }
    };
    if !is_fresh {
      return Ok(None);
    }
    active.last_rx_at = Instant::now();
    active.decompress_inflight_cnt = active.decompress_inflight_cnt.saturating_add(1);
    let job_id = self.pool.next_id();
    self
      .pool
      .submit(ComputeTask::DecompressChunk {
        job_id,
        req_id: 0,
        file_id,
        chunk_index: frame.chunk_index,
        offset: frame.offset,
        raw_len: frame.raw_len,
        expected_digest: frame.chunk_digest,
        comp_type: frame.comp_type,
        payload: frame.payload,
      })
      .await?;
    Ok(Some(job_id))
  }

  /// Discards any buffered early `DataFrame`s for `file_id`.
  pub fn discard_early_data(&mut self, file_id: u32) {
    if let Some(frame_li) = self.early_data_map.remove(&file_id) {
      self.early_data_frame_cnt = self.early_data_frame_cnt.saturating_sub(frame_li.len());
      for frame in frame_li {
        self.early_data_bytes = self.early_data_bytes.saturating_sub(frame.payload.len());
      }
    }
  }

  /// Validates and enqueues an inbound `DataFrame` onto `ComputePool` for
  /// concurrent multi-core decompression + digest verification. Buffers early
  /// chunks into `early_data_map` if they race ahead of `ManifestBatch` or `ChunkSig`.
  pub async fn submit_inbound_data_frame(
    &mut self,
    file_id: u32,
    frame: EarlyDataFrame,
  ) -> Result<Option<u64>> {
    self.counter.data_frame_cnt += 1;
    self
      .counter
      .record_codec(frame.comp_type, frame.payload.len());
    if !self.active_dl_map.contains_key(&file_id) {
      // Drop only frames whose chunk is already persisted on disk for a
      // complete entry. Outdated files await `ManifestBatch`/`ChunkSig`.
      if let Some(path) = self
        .remote_path_by_id(file_id)
        .or_else(|| self.local_path_by_id(file_id))
        && let Some(entry) = self.catalog.get(path)
        && !entry.tombstone
        && entry.lengthy.is_complete()
        && let Some(meta) = entry.chunk_li.get(frame.chunk_index as usize)
        && meta.len == frame.raw_len
        && meta.digest == frame.chunk_digest
        && entry.chunk_off_li.get(frame.chunk_index as usize) == Some(&frame.offset)
      {
        return Ok(None);
      }
      if self.early_data_frame_cnt < MAX_EARLY_FRAME_CNT
        && self.early_data_bytes.saturating_add(frame.payload.len()) <= MAX_EARLY_DATA_BYTES
      {
        self.early_data_frame_cnt += 1;
        self.early_data_bytes = self.early_data_bytes.saturating_add(frame.payload.len());
        self.early_data_map.entry(file_id).or_default().push(frame);
      }
      return Ok(None);
    }
    self.submit_active_frame(file_id, frame).await
  }

  /// Drains any buffered early `DataFrame`s for `file_id` right after
  /// `active_dl_map[file_id]` has been opened.
  pub async fn drain_early_data(
    &mut self,
    file_id: u32,
    decompress_inflight: &mut HashSet<u64>,
  ) -> Result<()> {
    let Some(frame_li) = self.early_data_map.remove(&file_id) else {
      return Ok(());
    };
    self.early_data_frame_cnt = self.early_data_frame_cnt.saturating_sub(frame_li.len());
    // Deduct all queued bytes up front so an early return cannot leak the
    // accounting and permanently reject later early frames.
    let queued_bytes: usize = frame_li.iter().map(|frame| frame.payload.len()).sum();
    self.early_data_bytes = self.early_data_bytes.saturating_sub(queued_bytes);
    for frame in frame_li {
      if let Some(job_id) = self.submit_active_frame(file_id, frame).await? {
        decompress_inflight.insert(job_id);
        if decompress_inflight.len() >= MAX_RX_PIPELINE {
          let _ = self
            .drain_decompress_jobs(decompress_inflight, MAX_RX_PIPELINE / 2)
            .await?;
        }
      }
    }
    Ok(())
  }

  /// Applies a completed `DecompressChunk` output, deduplicating by chunk index
  /// and verifying the full-file BLAKE3 root before promotion.
  #[expect(
    clippy::too_many_arguments,
    reason = "decompressed chunk completion needs every wire field of the chunk"
  )]
  pub async fn finish_decompressed_chunk(
    &mut self,
    file_id: u32,
    chunk_index: u32,
    offset: u64,
    raw_len: u32,
    chunk_digest: [u8; 16],
    result: Result<Bytes>,
  ) -> Result<Option<WillowPath>> {
    if let Some(active) = self.active_dl_map.get_mut(&file_id) {
      active.decompress_inflight_cnt = active.decompress_inflight_cnt.saturating_sub(1);
    }
    let raw = result?;
    if raw.len() != raw_len as usize {
      return Err(Error::DigestMismatch);
    }
    let Some(active) = self.active_dl_map.get_mut(&file_id) else {
      return Ok(None);
    };
    let is_complete = match &mut active.chunks {
      DownloadChunks::Indexed {
        chunk_li,
        offset_li,
        missing_idx_set,
      } => {
        let Some(meta) = chunk_li.get(chunk_index as usize) else {
          return Err(Error::Protocol);
        };
        let expect_off = chunk_offset_at(offset_li, chunk_index)?;
        if expect_off != offset || raw.len() != meta.len as usize {
          return Err(Error::DigestMismatch);
        }
        if !missing_idx_set.remove(&chunk_index) {
          return Ok(None);
        }
        missing_idx_set.is_empty()
      }
      DownloadChunks::FullStream {
        received_idx_set,
        received_byte_cnt,
        received_meta_li,
      } => {
        if raw_len == 0
          || offset
            .checked_add(u64::from(raw_len))
            .is_none_or(|end| end > active.entry.payload_len)
        {
          return Err(Error::DigestMismatch);
        }
        if !received_idx_set.insert(chunk_index) {
          return Ok(None);
        }
        *received_byte_cnt = received_byte_cnt.saturating_add(u64::from(raw_len));
        received_meta_li.push((chunk_index, offset, raw_len, chunk_digest));
        *received_byte_cnt >= active.entry.payload_len
      }
    };

    active.last_rx_at = Instant::now();
    async_write_chunk(&mut active.part_file, offset, raw).await?;
    self.add_logical_progress(u64::from(raw_len));
    if !is_complete {
      return Ok(None);
    }

    let Some(finished) = self.active_dl_map.remove(&file_id) else {
      return Ok(None);
    };
    self.discard_early_data(file_id);
    let total_len = finished.entry.payload_len;
    let chunk_li = match finished.chunks {
      DownloadChunks::Indexed { chunk_li, .. } => chunk_li,
      DownloadChunks::FullStream {
        received_byte_cnt,
        mut received_meta_li,
        ..
      } => {
        if received_byte_cnt != total_len {
          let _ = async_remove_optional(&finished.part_path).await;
          return Err(Error::DigestMismatch);
        }
        received_meta_li.sort_unstable_by_key(|(idx, ..)| *idx);
        let mut chunk_vec = Vec::with_capacity(received_meta_li.len());
        let mut sum = 0u64;
        for (expect_idx, (idx, chunk_off, len, digest)) in received_meta_li.into_iter().enumerate()
        {
          if idx as usize != expect_idx || chunk_off != sum {
            let _ = async_remove_optional(&finished.part_path).await;
            return Err(Error::DigestMismatch);
          }
          sum = sum.saturating_add(u64::from(len));
          chunk_vec.push(ChunkMeta { len, digest });
        }
        if sum != total_len {
          let _ = async_remove_optional(&finished.part_path).await;
          return Err(Error::DigestMismatch);
        }
        rc_chunk_li(chunk_vec)
      }
    };

    let digest = finished.entry.payload_digest;
    let mut part_guard = finished._part_guard;
    self
      .finalize_part(FinalizeReq {
        part_file: finished.part_file,
        part_path: &finished.part_path,
        target_path: &finished.target_path,
        rel_path: &finished.rel_path,
        expected_root: digest,
        mtime_ns: finished.mtime_ns,
        verify_root: !finished.root_trusted,
      })
      .await?;
    part_guard.disarm();

    let done_path = finished.willow_path.clone();
    self.catalog.put(CatalogEntry::live_with_avg(
      finished.entry,
      total_len,
      finished.chunk_avg_len,
      Rc::clone(&chunk_li),
    ));
    self.baseline.set(finished.rel_path.clone(), digest);
    self.cache.upsert(
      finished.rel_path,
      FileChunkIndex {
        mtime_ns: finished.mtime_ns,
        size: total_len,
        chunk_avg_len: finished.chunk_avg_len,
        root_digest: digest,
        chunk_li,
      },
    );
    Ok(Some(done_path))
  }

  /// Drains pipelined `DecompressChunk` jobs from `inflight` down to
  /// `target_len`, returning any file paths that finished during draining.
  pub async fn drain_decompress_jobs(
    &mut self,
    inflight: &mut HashSet<u64>,
    target_len: usize,
  ) -> Result<Vec<WillowPath>> {
    let mut completed_li = Vec::new();
    while inflight.len() > target_len {
      let ComputeOutput::DecompressChunk {
        job_id,
        file_id,
        chunk_index,
        offset,
        raw_len,
        chunk_digest,
        result,
        ..
      } = self.pool.recv_any_in(inflight).await?
      else {
        return Err(Error::Protocol);
      };
      inflight.remove(&job_id);
      if let Some(done_path) = self
        .finish_decompressed_chunk(file_id, chunk_index, offset, raw_len, chunk_digest, result)
        .await?
      {
        completed_li.push(done_path);
      }
    }
    Ok(completed_li)
  }
}
