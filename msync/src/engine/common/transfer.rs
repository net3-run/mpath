use std::{collections::VecDeque, mem, path::PathBuf};

use bytes::Bytes;
use ihash::{HashSet, HashSetExt};
use log::trace;
use mpath_link::AsyncLink;
use mpath_qio::{QioMpConn, SlabPage};
use qio::fs::OpenOpt;

use crate::{
  Error, Result,
  auth::{AuthSession, SyncAuth},
  catalog::CatalogEntry,
  chunk::{FileChunkIndex, SMALL_FILE_MAX, empty_chunk_li},
  engine::common::{TransferCtx, random_nonce},
  model::{Entry, Path as WillowPath, PayloadDigest, SubspaceId, Timestamp},
  pipeline::{
    ComputeOutput, ComputeTask, async_read_file_batch, async_read_slice_file,
    async_write_atomic_batch, is_valid_sync_rel, set_file_mtime,
  },
  proto::SyncFrame,
  slab::PackBatchEntry,
  space::{rel_to_fs_path_cached, willow_to_rel_path},
};

struct PendingSmallFile {
  rel: String,
  fs_path: PathBuf,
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

impl TransferCtx {
  /// Pipelined sender for requested chunks of one large file.
  pub async fn stream_file_chunk_li<L: AsyncLink<SlabPage> + 'static>(
    &mut self,
    conn: &QioMpConn<L>,
    out_stream: u32,
    req_id: u32,
    entry: &CatalogEntry,
    index_li: &[u32],
  ) -> Result<()> {
    let handle = conn.handle();
    let rel = willow_to_rel_path(&entry.lengthy.entry.path);
    let fs_path = rel_to_fs_path_cached(&self.root, &rel, &mut self.verified_dir_set)?;
    let file = OpenOpt::new().read(true).open(&fs_path).await?;
    let max_inflight = 16usize;
    let mut inflight: HashSet<u64> = HashSet::with_capacity(max_inflight);
    let mut completed = 0usize;
    let mut next_idx = 0usize;

    while completed < index_li.len() {
      while inflight.len() < max_inflight && next_idx < index_li.len() {
        let chunk_index = index_li[next_idx];
        next_idx += 1;
        let Some(meta) = entry.chunk_li.get(chunk_index as usize) else {
          completed += 1;
          continue;
        };
        let raw = async_read_slice_file(&file, meta.offset, meta.len as usize).await?;
        let job_id = self.pool.next_id();
        self
          .pool
          .submit(ComputeTask::CompressChunk {
            job_id,
            req_id,
            path: entry.lengthy.entry.path.clone(),
            chunk_index,
            offset: meta.offset,
            digest: meta.digest,
            raw,
          })
          .await?;
        inflight.insert(job_id);
      }

      if !inflight.is_empty() {
        let ComputeOutput::CompressChunk {
          job_id,
          req_id: rid,
          path,
          chunk_index,
          offset,
          raw_len,
          digest,
          comp_type,
          payload,
        } = self.pool.recv_any_in(&inflight).await?
        else {
          return Err(Error::Protocol);
        };
        inflight.remove(&job_id);
        trace!(
          "tx chunk path={path} idx={chunk_index} off={offset} raw={raw_len} enc={}",
          payload.len()
        );
        completed += 1;
        if completed.is_multiple_of(16) {
          self.sync_net_speed(conn);
        }
        self.counter.data_frame_cnt += 1;
        self.counter.record_codec(comp_type, payload.len());
        self.pacer.pace(payload.len()).await;
        self
          .send_frame(
            handle,
            out_stream,
            &SyncFrame::DataFrame {
              req_id: rid,
              path,
              chunk_index,
              offset,
              raw_len,
              chunk_digest: digest,
              comp_type,
              payload,
            },
          )
          .await?;
      }
    }
    let _ = file.close().await;
    Ok(())
  }

  /// Pipelined sender for small files (`<= 32 KiB`) packed into 256..512 KiB
  /// `PackBatchFrame` super-slabs.
  pub async fn stream_small_pack_batch_li<L: AsyncLink<SlabPage> + 'static>(
    &mut self,
    conn: &QioMpConn<L>,
    out_stream: u32,
    entry_li: &[CatalogEntry],
    base_batch_id: u32,
  ) -> Result<()> {
    const MAX_GROUP_BYTES: usize = 512 * 1024;
    const MAX_GROUP_FILE_CNT: usize = 256;
    const MAX_PACK_INFLIGHT: usize = 8;

    let mut pending_li: Vec<PendingSmallFile> = Vec::new();
    let mut acc_len = 0usize;
    let mut batch_id = base_batch_id;
    let mut inflight_q: VecDeque<u64> = VecDeque::with_capacity(MAX_PACK_INFLIGHT);

    for item in entry_li {
      if item.tombstone || item.lengthy.entry.payload_len as usize > SMALL_FILE_MAX {
        continue;
      }
      let rel = willow_to_rel_path(&item.lengthy.entry.path);
      let fs_path = rel_to_fs_path_cached(&self.root, &rel, &mut self.verified_dir_set)?;
      let len = item.lengthy.entry.payload_len;
      let est_len = len as usize + rel.len() + 64;
      if !pending_li.is_empty()
        && (acc_len + est_len > MAX_GROUP_BYTES || pending_li.len() >= MAX_GROUP_FILE_CNT)
      {
        let group = mem::take(&mut pending_li);
        acc_len = 0;
        let job_id = self.submit_pack_group(group).await?;
        inflight_q.push_back(job_id);
        if inflight_q.len() >= MAX_PACK_INFLIGHT
          && let Some(done_job) = inflight_q.pop_front()
        {
          self
            .recv_and_send_pack_job(conn, out_stream, done_job, &mut batch_id)
            .await?;
        }
      }
      acc_len += est_len;
      pending_li.push(PendingSmallFile {
        rel,
        fs_path,
        mtime_ns: item.lengthy.entry.timestamp.as_u64(),
        digest: item.lengthy.entry.payload_digest,
        len,
      });
    }

    if !pending_li.is_empty() {
      let job_id = self.submit_pack_group(pending_li).await?;
      inflight_q.push_back(job_id);
    }
    while let Some(done_job) = inflight_q.pop_front() {
      self
        .recv_and_send_pack_job(conn, out_stream, done_job, &mut batch_id)
        .await?;
    }
    Ok(())
  }

  async fn submit_pack_group(&mut self, pending_li: Vec<PendingSmallFile>) -> Result<u64> {
    let read_path_li: Vec<PathBuf> = pending_li
      .iter()
      .filter(|item| item.len > 0)
      .map(|item| item.fs_path.clone())
      .collect();
    let read_data_li = async_read_file_batch(read_path_li).await?;
    let mut data_iter = read_data_li.into_iter();
    let mut item_li = Vec::with_capacity(pending_li.len());
    for item in pending_li {
      let raw = if item.len == 0 {
        Vec::new()
      } else {
        data_iter.next().unwrap_or_default()
      };
      item_li.push((item.rel, item.mtime_ns, item.digest, Bytes::from(raw)));
    }
    let job_id = self.pool.next_id();
    self
      .pool
      .submit(ComputeTask::PackSmallBatch {
        job_id,
        batch_id: 0,
        item_li,
      })
      .await?;
    Ok(job_id)
  }

  async fn recv_and_send_pack_job<L: AsyncLink<SlabPage> + 'static>(
    &mut self,
    conn: &QioMpConn<L>,
    out_stream: u32,
    job_id: u64,
    batch_id: &mut u32,
  ) -> Result<()> {
    let handle = conn.handle();
    let ComputeOutput::PackSmallBatch { result, .. } = self.pool.recv_job(job_id).await? else {
      return Err(Error::Protocol);
    };
    for (_, comp_type, raw_len, payload) in result? {
      let id = *batch_id;
      *batch_id = id.wrapping_add(1);
      self.counter.pack_frame_cnt += 1;
      self.counter.record_codec(comp_type, payload.len());
      self.pacer.pace(payload.len()).await;
      self
        .send_frame(
          handle,
          out_stream,
          &SyncFrame::PackBatchFrame {
            batch_id: id,
            comp_type,
            raw_len,
            payload,
          },
        )
        .await?;
    }
    self.sync_net_speed(conn);
    Ok(())
  }

  pub(crate) async fn unpack_pack_batch(
    &mut self,
    comp_type: u8,
    payload: Bytes,
  ) -> Result<Vec<(PackBatchEntry, Bytes)>> {
    self.counter.pack_frame_cnt += 1;
    self.counter.record_codec(comp_type, payload.len());
    let job_id = self.pool.next_id();
    self
      .pool
      .submit(ComputeTask::UnpackSmallBatch {
        job_id,
        batch_id: 0,
        comp_type,
        payload,
      })
      .await?;
    let ComputeOutput::UnpackSmallBatch { result, .. } = self.pool.recv_job(job_id).await? else {
      return Err(Error::Protocol);
    };
    result
  }

  pub(crate) async fn record_packed_entry(
    &mut self,
    lookup_path: &WillowPath,
    write_path: WillowPath,
    write_rel: String,
    meta: &PackBatchEntry,
    subspace_fallback: SubspaceId,
  ) -> Result<()> {
    let fs_path = rel_to_fs_path_cached(&self.root, &write_rel, &mut self.verified_dir_set)?;
    let catalog_entry = if let Some(remote) = self.remote_meta_map.get(lookup_path) {
      let mut cloned = remote.clone();
      cloned.lengthy.entry.path = write_path;
      cloned
        .lengthy
        .set_available(cloned.lengthy.entry.payload_len);
      cloned
    } else {
      let entry = Entry::new(
        subspace_fallback,
        write_path,
        Timestamp::new(meta.mtime_ns),
        u64::from(meta.len),
        meta.digest,
      );
      CatalogEntry::live(entry, u64::from(meta.len), empty_chunk_li())
    };
    self.catalog.put(catalog_entry);
    self.baseline.set(write_rel.clone(), meta.digest);
    self.cache.upsert(
      write_rel,
      FileChunkIndex {
        mtime_ns: meta.mtime_ns,
        size: u64::from(meta.len),
        root_digest: meta.digest,
        chunk_li: empty_chunk_li(),
      },
    );
    set_file_mtime(&fs_path, meta.mtime_ns).await?;
    Ok(())
  }

  /// Validates one decoded `PackBatchEntry` against expected paths and metadata.
  pub(crate) fn validate_pack_entry(
    expected_set: &HashSet<WillowPath>,
    meta: &PackBatchEntry,
    expected_entry: Option<&CatalogEntry>,
    orig_path: &WillowPath,
  ) -> Result<()> {
    if !expected_set.contains(orig_path) {
      return Err(Error::Permission(orig_path.to_string()));
    }
    let Some(expected) = expected_entry else {
      return Err(Error::Protocol);
    };
    if expected.tombstone
      || expected.lengthy.entry.payload_digest != meta.digest
      || expected.lengthy.entry.payload_len != u64::from(meta.len)
    {
      return Err(Error::DigestMismatch);
    }
    Ok(())
  }

  /// Validates already-unpacked `PackBatchFrame` entries, writes small files
  /// atomically, and updates catalog/cache without re-decompressing on retry.
  pub(crate) async fn apply_unpacked_pack_batch<A: SyncAuth>(
    &mut self,
    unpacked: &[(PackBatchEntry, Bytes)],
    subspace_fallback: SubspaceId,
    write_auth: Option<(&A, &AuthSession)>,
    expected_set: &HashSet<WillowPath>,
    use_remote_meta_map: bool,
    defer_on_missing: bool,
  ) -> Result<PackApply> {
    let mut path_li = Vec::with_capacity(unpacked.len());
    for (entry_meta, _) in unpacked {
      if !is_valid_sync_rel(&entry_meta.rel_path) {
        return Err(Error::PathEscape);
      }
      if self.is_ignored_rel(&entry_meta.rel_path) {
        path_li.push(None);
        continue;
      }
      let willow_path = WillowPath::parse(&entry_meta.rel_path)?;
      if let Some((auth, session)) = write_auth
        && !auth.can_write(session, &willow_path)
      {
        return Err(Error::Permission(willow_path.to_string()));
      }
      if !expected_set.contains(&willow_path) {
        if defer_on_missing {
          return Ok(PackApply::PendingManifest);
        }
        return Err(Error::Permission(willow_path.to_string()));
      }
      let expected_entry = if use_remote_meta_map {
        self.remote_meta_map.get(&willow_path)
      } else {
        self.catalog.get(&willow_path)
      };
      Self::validate_pack_entry(expected_set, entry_meta, expected_entry, &willow_path)?;
      path_li.push(Some(willow_path));
    }

    let mut write_li = Vec::with_capacity(unpacked.len());
    let mut meta_li = Vec::with_capacity(unpacked.len());
    for ((entry_meta, data), maybe_path) in unpacked.iter().zip(path_li) {
      let Some(willow_path) = maybe_path else {
        continue;
      };
      write_li.push((entry_meta.rel_path.clone(), data.clone(), random_nonce()?));
      meta_li.push((entry_meta, willow_path));
    }
    async_write_atomic_batch(
      &self.root,
      write_li,
      &mut self.created_dir_set,
      &mut self.verified_dir_set,
    )
    .await?;

    let mut applied_li = Vec::with_capacity(meta_li.len());
    for (entry_meta, willow_path) in meta_li {
      self
        .record_packed_entry(
          &willow_path,
          willow_path.clone(),
          entry_meta.rel_path.clone(),
          entry_meta,
          subspace_fallback,
        )
        .await?;
      applied_li.push(willow_path);
    }
    Ok(PackApply::Applied(applied_li))
  }

  /// Unpacks a `PackBatchFrame`, writes small files atomically, and updates catalog/cache.
  pub async fn apply_pack_batch_frame<A: SyncAuth>(
    &mut self,
    comp_type: u8,
    payload: Bytes,
    subspace_fallback: SubspaceId,
    write_auth: Option<(&A, &AuthSession)>,
    expected_set: &HashSet<WillowPath>,
    use_remote_meta_map: bool,
  ) -> Result<Vec<WillowPath>> {
    let unpacked = self.unpack_pack_batch(comp_type, payload).await?;
    match self
      .apply_unpacked_pack_batch(
        &unpacked,
        subspace_fallback,
        write_auth,
        expected_set,
        use_remote_meta_map,
        false,
      )
      .await?
    {
      PackApply::Applied(applied_li) => Ok(applied_li),
      PackApply::PendingManifest => Err(Error::Protocol),
    }
  }
}
