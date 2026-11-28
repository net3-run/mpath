use std::{collections::VecDeque, mem, rc::Rc};

use bytes::Bytes;
use ihash::{HashMap, HashSet, HashSetExt};
use log::trace;
use mpath_link::AsyncLink;
use mpath_qio::{MpShardHandle, QioMpConn, SlabPage};
use qio::fs::{OpenOpt, metadata as fs_metadata};

use crate::{
  Error, Result,
  auth::{AuthSession, SyncAuth},
  catalog::CatalogEntry,
  chunk::{
    ChunkMeta, FileChunkIndex, SMALL_FILE_MAX, build_delta_plan, chunk_offset_li, empty_chunk_li,
    rc_chunk_li,
  },
  engine::common::{InboundChunkSig, PendingSig, TransferCtx, random_nonce},
  model::{Entry, Path as WillowPath, PayloadDigest, SubspaceId, Timestamp},
  pipeline::{
    ComputeOutput, ComputeTask, async_read_file_batch, async_read_slice_file,
    async_write_atomic_batch, is_valid_sync_rel,
  },
  proto::{ChunkSelection, SyncFrame, decode_chunk_list, encode_chunk_list},
  slab::{DECODE_LIMIT_MAX, PackBatchEntry},
  space::{rel_to_fs_path, rel_to_fs_path_cached},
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

impl TransferCtx {
  /// Pipelined sender for requested chunks of one large file identified by `file_id`.
  pub async fn stream_file_chunk_li<L: AsyncLink<SlabPage> + 'static>(
    &mut self,
    conn: &QioMpConn<L>,
    out_stream: u32,
    req_id: u32,
    file_id: u32,
    entry: &CatalogEntry,
    index_li: &[u32],
  ) -> Result<()> {
    let handle = conn.handle();
    let rel = entry.lengthy.entry.path.as_rel();
    let fs_path = rel_to_fs_path_cached(&self.root, rel, &mut self.verified_dir_set)?;
    let file = OpenOpt::new().read(true).open(&fs_path).await?;
    let offset_li = chunk_offset_li(&entry.chunk_li);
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
        let offset = offset_li.get(chunk_index as usize).copied().unwrap_or(0);
        let raw = async_read_slice_file(&file, offset, meta.len as usize).await?;
        let job_id = self.pool.next_id();
        self
          .pool
          .submit(ComputeTask::CompressChunk {
            job_id,
            req_id,
            file_id,
            chunk_index,
            offset,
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
          file_id: fid,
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
          "tx chunk file_id={fid} idx={chunk_index} off={offset} raw={raw_len} enc={}",
          payload.len()
        );
        completed += 1;
        if completed.is_multiple_of(16) {
          self.sync_net_speed(conn);
        }
        self.counter.data_frame_cnt += 1;
        self.counter.record_codec(comp_type, payload.len());
        self.add_logical_progress(u64::from(raw_len));
        self.pacer.pace(payload.len()).await;
        self
          .send_frame(
            handle,
            out_stream,
            &SyncFrame::DataFrame {
              req_id: rid,
              file_id: fid,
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

  /// Compresses and sends a `ChunkSig` response for a peer's `GetSig` request.
  pub(crate) async fn send_chunk_sig(
    &mut self,
    handle: &MpShardHandle,
    ctrl_stream: u32,
    req_id: u32,
    file_id: u32,
    entry: &CatalogEntry,
  ) -> Result<()> {
    let raw = encode_chunk_list(&entry.chunk_li)?;
    let job_id = self.pool.next_id();
    self
      .pool
      .submit(ComputeTask::CompressBlob {
        job_id,
        tag: req_id,
        raw,
      })
      .await?;
    let ComputeOutput::CompressBlob {
      comp_type, payload, ..
    } = self.pool.recv_job(job_id).await?
    else {
      return Err(Error::Protocol);
    };
    self.counter.record_codec(comp_type, payload.len());
    self
      .send_frame(
        handle,
        ctrl_stream,
        &SyncFrame::ChunkSig {
          req_id,
          file_id,
          root_digest: entry.lengthy.entry.payload_digest,
          chunk_avg_len: entry.chunk_avg_len,
          comp_type,
          payload,
        },
      )
      .await
  }

  async fn decompress_chunk_sig(
    &mut self,
    comp_type: u8,
    payload: Bytes,
  ) -> Result<Vec<ChunkMeta>> {
    self.counter.record_codec(comp_type, payload.len());
    let job_id = self.pool.next_id();
    self
      .pool
      .submit(ComputeTask::DecompressBlob {
        job_id,
        tag: 0,
        comp_type,
        payload,
        max_len: DECODE_LIMIT_MAX,
      })
      .await?;
    let ComputeOutput::DecompressBlob { result, .. } = self.pool.recv_job(job_id).await? else {
      return Err(Error::Protocol);
    };
    let raw = result?;
    decode_chunk_list(&raw)
  }

  async fn rechunk_local_if_needed(
    &mut self,
    rel_path: &str,
    local_avg: u32,
    local_chunks: Rc<[ChunkMeta]>,
    target_avg: u32,
  ) -> Result<Rc<[ChunkMeta]>> {
    if target_avg == 0 {
      return Ok(empty_chunk_li());
    }
    if local_avg == target_avg && !local_chunks.is_empty() {
      return Ok(local_chunks);
    }
    let fs_path = rel_to_fs_path(&self.root, rel_path)?;
    if fs_metadata(&fs_path).await.is_err() {
      return Ok(empty_chunk_li());
    }
    let job_id = self.pool.next_id();
    self
      .pool
      .submit(ComputeTask::ChunkFile {
        job_id,
        idx: 0,
        path: fs_path,
        avg_len: Some(target_avg as usize),
      })
      .await?;
    let ComputeOutput::ChunkFile { result, .. } = self.pool.recv_job(job_id).await? else {
      return Err(Error::Protocol);
    };
    let (_, _, chunk_vec) = result?;
    Ok(rc_chunk_li(chunk_vec))
  }

  /// Resolves a `ChunkSig` response into a delta download (sending `ChunkNeed`),
  /// returning `Some(path)` if 100% of blocks were reused locally without fetch.
  pub(crate) async fn complete_pending_sig(
    &mut self,
    handle: &MpShardHandle,
    ctrl_tx: u32,
    sig: InboundChunkSig,
    pending_sig_map: &mut HashMap<u32, PendingSig>,
    decompress_inflight: &mut HashSet<u64>,
  ) -> Result<Option<WillowPath>> {
    let InboundChunkSig {
      file_id,
      root_digest,
      chunk_avg_len,
      comp_type,
      payload,
    } = sig;
    let Some(pending) = pending_sig_map.remove(&file_id) else {
      return Ok(None);
    };
    let mut remote = pending.remote;
    if root_digest != remote.lengthy.entry.payload_digest {
      return Err(Error::Protocol);
    }
    let chunk_vec = self.decompress_chunk_sig(comp_type, payload).await?;
    let sum: u64 = chunk_vec.iter().map(|c| u64::from(c.len)).sum();
    if sum != remote.lengthy.entry.payload_len {
      return Err(Error::Protocol);
    }
    remote.chunk_avg_len = chunk_avg_len;
    remote.chunk_li = rc_chunk_li(chunk_vec);

    let path = remote.lengthy.entry.path.clone();
    let rel_owned = path.as_rel().to_owned();
    let (local_avg, local_cached) = if let Some(cur) = self
      .catalog
      .get(&path)
      .filter(|e| !e.tombstone && e.lengthy.is_complete())
    {
      (cur.chunk_avg_len, Rc::clone(&cur.chunk_li))
    } else if let Some(cached) = self.cache.get_entry(&rel_owned) {
      (cached.chunk_avg_len, Rc::clone(&cached.chunk_li))
    } else {
      (0, empty_chunk_li())
    };
    let local_chunk_li = self
      .rechunk_local_if_needed(&rel_owned, local_avg, local_cached, chunk_avg_len)
      .await?;

    let delta = build_delta_plan(&remote.chunk_li, &local_chunk_li);
    if let Some(active) = self.begin_delta_download(file_id, &remote, &delta).await? {
      let selection = ChunkSelection::from_missing(&delta.missing_index_li, delta.total_chunk_cnt);
      let req_id = self.alloc_req_id();
      self.active_dl_map.insert(file_id, active);
      self.drain_early_data(file_id, decompress_inflight).await?;
      self
        .send_frame(
          handle,
          ctrl_tx,
          &SyncFrame::ChunkNeed {
            req_id,
            file_id,
            expected_root: remote.lengthy.entry.payload_digest,
            stream_class: pending.stream_class,
            retry: false,
            selection,
          },
        )
        .await?;
      Ok(None)
    } else {
      self.discard_early_data(file_id);
      let total_len = remote.lengthy.entry.payload_len;
      let digest = remote.lengthy.entry.payload_digest;
      let mtime_ns = remote.lengthy.entry.timestamp.as_u64();
      let chunk_li = Rc::clone(&remote.chunk_li);
      remote.lengthy.set_available(total_len);
      self.catalog.put(remote);
      self.baseline.set(rel_owned.clone(), digest);
      self.cache.upsert(
        rel_owned,
        FileChunkIndex {
          mtime_ns,
          size: total_len,
          chunk_avg_len,
          root_digest: digest,
          chunk_li,
        },
      );
      Ok(Some(path))
    }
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
    const MAX_PACK_INFLIGHT: usize = 8;

    let mut batch_id = base_batch_id;
    let mut inflight_q: VecDeque<(u64, u64)> = VecDeque::with_capacity(MAX_PACK_INFLIGHT);

    for group in group_small_entry_li(entry_li) {
      let submitted = self.submit_small_pack_group(group).await?;
      inflight_q.push_back(submitted);
      if inflight_q.len() >= MAX_PACK_INFLIGHT
        && let Some((done_job, logical_bytes)) = inflight_q.pop_front()
      {
        self
          .recv_and_send_pack_job(conn, out_stream, done_job, logical_bytes, &mut batch_id)
          .await?;
      }
    }

    while let Some((done_job, logical_bytes)) = inflight_q.pop_front() {
      self
        .recv_and_send_pack_job(conn, out_stream, done_job, logical_bytes, &mut batch_id)
        .await?;
    }
    Ok(())
  }

  pub(crate) async fn submit_small_pack_group(
    &mut self,
    item_meta_li: Vec<CatalogEntry>,
  ) -> Result<(u64, u64)> {
    let mut pending_li = Vec::with_capacity(item_meta_li.len());
    let mut read_path_li = Vec::with_capacity(item_meta_li.len());
    let mut logical_bytes = 0u64;
    for item in &item_meta_li {
      let rel = item.lengthy.entry.path.as_rel().to_owned();
      let fs_path = rel_to_fs_path_cached(&self.root, &rel, &mut self.verified_dir_set)?;
      let len = item.lengthy.entry.payload_len;
      logical_bytes = logical_bytes.saturating_add(len);
      if len > 0 {
        read_path_li.push(fs_path.clone());
      }
      pending_li.push(PendingSmallFile {
        rel,
        mtime_ns: item.lengthy.entry.timestamp.as_u64(),
        digest: item.lengthy.entry.payload_digest,
        len,
      });
    }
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
    Ok((job_id, logical_bytes))
  }

  pub(crate) async fn send_packed_batch_li<L: AsyncLink<SlabPage> + 'static>(
    &mut self,
    conn: &QioMpConn<L>,
    out_stream: u32,
    packed_li: Vec<(u32, u8, u32, Bytes)>,
    logical_bytes: u64,
    batch_id: &mut u32,
  ) -> Result<()> {
    let handle = conn.handle();
    for (_, comp_type, raw_len, payload) in packed_li {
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
    self.add_logical_progress(logical_bytes);
    self.sync_net_speed(conn);
    Ok(())
  }

  async fn recv_and_send_pack_job<L: AsyncLink<SlabPage> + 'static>(
    &mut self,
    conn: &QioMpConn<L>,
    out_stream: u32,
    job_id: u64,
    logical_bytes: u64,
    batch_id: &mut u32,
  ) -> Result<()> {
    let ComputeOutput::PackSmallBatch { result, .. } = self.pool.recv_job(job_id).await? else {
      return Err(Error::Protocol);
    };
    self
      .send_packed_batch_li(conn, out_stream, result?, logical_bytes, batch_id)
      .await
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
    let catalog_entry = if let Some(mut remote) = self.remote_meta_map.remove(lookup_path) {
      remote.lengthy.entry.path = write_path;
      remote
        .lengthy
        .set_available(remote.lengthy.entry.payload_len);
      remote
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
    self.add_logical_progress(u64::from(meta.len));
    self.baseline.set(write_rel.clone(), meta.digest);
    self.cache.upsert(
      write_rel,
      FileChunkIndex {
        mtime_ns: meta.mtime_ns,
        size: u64::from(meta.len),
        chunk_avg_len: 0,
        root_digest: meta.digest,
        chunk_li: empty_chunk_li(),
      },
    );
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
      write_li.push((
        entry_meta.rel_path.clone(),
        data.clone(),
        random_nonce()?,
        entry_meta.mtime_ns,
      ));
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
