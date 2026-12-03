//! Small-file pack batch encoding and application.

use super::*;

impl TransferCtx {
  /// Pipelined sender for small files (`<= 32 KiB`) packed into 256..512 KiB
  /// `PackBatchFrame` super-slabs.
  pub async fn stream_small_pack_batch_li<L: AsyncLink<SlabPage> + 'static>(
    &mut self,
    conn: &HioMpConn<L>,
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
      let fs_path = rel_to_fs_path(&self.root, &rel)?;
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
    conn: &HioMpConn<L>,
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
    conn: &HioMpConn<L>,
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
  #[expect(
    clippy::too_many_arguments,
    reason = "pack apply needs the entries, subspace, auth, and expected path set"
  )]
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
    async_write_atomic_batch(&self.root, write_li, &mut self.created_dir_set).await?;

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
  #[expect(
    clippy::too_many_arguments,
    reason = "pack frame apply needs the compression fields, auth, and expected path set"
  )]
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
