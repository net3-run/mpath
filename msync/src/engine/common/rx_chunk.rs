use std::sync::Arc;

use bytes::Bytes;
use ihash::HashSet;

use crate::{
  Error, Result,
  catalog::CatalogEntry,
  chunk::FileChunkIndex,
  engine::common::{EarlyDataFrame, MAX_EAGER_PUSH_BYTES, MAX_RX_PIPELINE, TransferCtx},
  model::Path as WillowPath,
  pipeline::{ComputeOutput, ComputeTask, async_write_chunk},
};

const MAX_EARLY_DATA_BYTES: usize = MAX_EAGER_PUSH_BYTES;

impl TransferCtx {
  async fn submit_active_frame(
    &mut self,
    path: &WillowPath,
    frame: EarlyDataFrame,
  ) -> Result<Option<u64>> {
    let Some(active) = self.active_dl_map.get(path) else {
      return Ok(None);
    };
    let Some(meta) = active.chunk_li.get(frame.chunk_index as usize) else {
      return Err(Error::Protocol);
    };
    if meta.offset != frame.offset || meta.digest != frame.chunk_digest {
      return Err(Error::DigestMismatch);
    }
    if !active.missing_idx_set.contains(&frame.chunk_index) {
      return Ok(None);
    }
    let job_id = self.pool.next_id();
    self
      .pool
      .submit(ComputeTask::DecompressChunk {
        job_id,
        req_id: 0,
        path: path.clone(),
        chunk_index: frame.chunk_index,
        offset: frame.offset,
        expected_digest: frame.chunk_digest,
        comp_type: frame.comp_type,
        payload: frame.payload,
      })
      .await?;
    Ok(Some(job_id))
  }

  /// Discards any buffered early `DataFrame`s for `path` (e.g. empty or matched file).
  pub fn discard_early_data_for_path(&mut self, path: &WillowPath) {
    if let Some(frame_li) = self.early_data_map.remove(path) {
      for frame in frame_li {
        self.early_data_bytes = self.early_data_bytes.saturating_sub(frame.payload.len());
      }
    }
  }

  /// Validates and enqueues an inbound `DataFrame` onto `ComputePool` for
  /// concurrent multi-core decompression + BLAKE3 verification. Buffers early
  /// chunks into `early_data_map` if they race ahead of `ManifestBatch`.
  pub async fn submit_inbound_data_frame(
    &mut self,
    path: &WillowPath,
    chunk_index: u32,
    offset: u64,
    chunk_digest: [u8; 32],
    comp_type: u8,
    payload: Bytes,
  ) -> Result<Option<u64>> {
    self.counter.data_frame_cnt += 1;
    self.counter.record_codec(comp_type, payload.len());
    let frame = EarlyDataFrame {
      chunk_index,
      offset,
      chunk_digest,
      comp_type,
      payload,
    };
    if !self.active_dl_map.contains_key(path) {
      // Drop only frames whose chunk is already persisted on disk. Eager delta
      // chunks for an outdated complete entry must still be buffered so they can
      // be drained once the matching `ManifestBatch` opens the download.
      if self.catalog.get(path).is_some_and(|e| {
        !e.tombstone
          && e.lengthy.is_complete()
          && e
            .chunk_li
            .get(chunk_index as usize)
            .is_some_and(|m| m.offset == offset && m.digest == chunk_digest)
      }) {
        return Ok(None);
      }
      if self.early_data_bytes.saturating_add(frame.payload.len()) <= MAX_EARLY_DATA_BYTES {
        self.early_data_bytes = self.early_data_bytes.saturating_add(frame.payload.len());
        self
          .early_data_map
          .entry(path.clone())
          .or_default()
          .push(frame);
      }
      return Ok(None);
    }
    self.submit_active_frame(path, frame).await
  }

  /// Drains any buffered early `DataFrame`s for `path` right after
  /// `active_dl_map[path]` has been opened.
  pub async fn drain_early_data_for_path(
    &mut self,
    path: &WillowPath,
    decompress_inflight: &mut HashSet<u64>,
  ) -> Result<()> {
    let Some(frame_li) = self.early_data_map.remove(path) else {
      return Ok(());
    };
    for frame in frame_li {
      self.early_data_bytes = self.early_data_bytes.saturating_sub(frame.payload.len());
      if let Some(job_id) = self.submit_active_frame(path, frame).await? {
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

  /// Applies a completed `DecompressChunk` output, deduplicating via
  /// `missing_idx_set.remove(&chunk_index)` and finalizing only once empty.
  pub async fn finish_decompressed_chunk(
    &mut self,
    path: WillowPath,
    chunk_index: u32,
    offset: u64,
    result: Result<Bytes>,
  ) -> Result<Option<WillowPath>> {
    let raw = result?;
    let Some(active) = self.active_dl_map.get_mut(&path) else {
      return Ok(None);
    };
    let Some(meta) = active.chunk_li.get(chunk_index as usize) else {
      return Err(Error::Protocol);
    };
    if meta.offset != offset || raw.len() != meta.len as usize {
      return Err(Error::DigestMismatch);
    }
    if !active.missing_idx_set.remove(&chunk_index) {
      return Ok(None);
    }
    async_write_chunk(&mut active.part_file, offset, raw).await?;
    if active.missing_idx_set.is_empty() {
      let Some(finished) = self.active_dl_map.remove(&path) else {
        return Ok(None);
      };
      self.discard_early_data_for_path(&path);
      let total_len = finished.entry.payload_len;
      let digest = finished.entry.payload_digest;
      self
        .finalize_verified_part(
          finished.part_file,
          &finished.part_path,
          &finished.target_path,
          digest,
        )
        .await?;
      self.catalog.put(CatalogEntry::live(
        finished.entry,
        total_len,
        Arc::clone(&finished.chunk_li),
      ));
      self.baseline.set(finished.rel_path.clone(), digest);
      self.cache.upsert(
        finished.rel_path,
        FileChunkIndex {
          mtime_ns: finished.mtime_ns,
          size: total_len,
          root_digest: digest,
          chunk_li: finished.chunk_li,
        },
      );
      return Ok(Some(path));
    }
    Ok(None)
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
        path,
        chunk_index,
        offset,
        result,
        ..
      } = self.pool.recv_any_in(inflight).await?
      else {
        return Err(Error::Protocol);
      };
      inflight.remove(&job_id);
      if let Some(done_path) = self
        .finish_decompressed_chunk(path, chunk_index, offset, result)
        .await?
      {
        completed_li.push(done_path);
      }
    }
    Ok(completed_li)
  }
}
