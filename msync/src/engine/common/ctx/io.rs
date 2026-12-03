//! TransferCtx io methods.

use super::*;

impl TransferCtx {
  /// Computes baseline deletion tombstones inline on Core 0 and inserts them
  /// into `self.catalog`.
  pub fn run_baseline_delete(
    &mut self,
    filter: &IgnoreFilter,
    subdir: Option<&WillowPath>,
    seen_rel: &HashSet<String>,
    subspace: SubspaceId,
  ) {
    let tombstone_li =
      apply_baseline_delete(filter, subdir, &self.baseline, seen_rel, subspace, now_ns());
    for tombstone in tombstone_li {
      self.catalog.put(tombstone);
    }
  }

  /// Sends a [`SyncFrame`] over `stream` and records wire byte telemetry.
  pub async fn send_frame(
    &mut self,
    handle: &MpShardHandle,
    stream: u32,
    frame: &SyncFrame,
  ) -> Result<()> {
    let wire = encode_wire_frame(frame)?;
    self.counter.record_wire_tx(wire.len());
    handle.send(stream, wire, false).await?;
    Ok(())
  }

  /// Decodes `chunk` and drains any immediately queued chunks into `(stream, SyncFrame)`.
  pub(crate) fn decode_chunk_frames(
    &mut self,
    handle: &MpShardHandle,
    chunk: Chunk,
  ) -> Result<Vec<(u32, SyncFrame)>> {
    let mut out = Vec::new();
    self.counter.record_wire_rx(chunk.data.len());
    for frame in self.mux.push_bytes(chunk.stream, chunk.data)? {
      out.push((chunk.stream, frame));
    }
    while let Some(next) = handle.try_recv() {
      self.counter.record_wire_rx(next.data.len());
      for frame in self.mux.push_bytes(next.stream, next.data)? {
        out.push((next.stream, frame));
      }
    }
    Ok(out)
  }

  /// Receives and decodes the next batch of frames on the multipath connection.
  pub async fn recv_frame_batch(
    &mut self,
    handle: &MpShardHandle,
    timeout_dur: Duration,
  ) -> Result<Vec<(u32, SyncFrame)>> {
    let first = match timeout(timeout_dur, handle.recv()).await {
      Ok(Some(chunk)) => chunk,
      Ok(None) => return Err(Error::UnexpectedEof),
      Err(_) => return Err(Error::Timeout),
    };
    self.decode_chunk_frames(handle, first)
  }

  /// Performs the client-side `AuthChallenge -> HandshakeReq -> HandshakeAck`
  /// exchange and returns the verified peer subspace.
  pub(crate) async fn client_handshake<A: SyncAuth>(
    &mut self,
    handle: &MpShardHandle,
    ctrl_tx: u32,
    auth: &A,
    req: ClientHandshakeReq<'_>,
  ) -> Result<SubspaceId> {
    let challenge_nonce = loop {
      let frame_li = self.recv_frame_batch(handle, req.io_timeout).await?;
      let mut found = None;
      for (_, frame) in frame_li {
        if let SyncFrame::AuthChallenge { version, nonce, .. } = frame {
          if version != PROTO_VERSION {
            return Err(Error::Version(version));
          }
          found = Some(nonce);
          break;
        }
      }
      if let Some(n) = found {
        break n;
      }
    };

    let mut client_nonce = [0u8; 32];
    rand_fill(&mut client_nonce)?;
    let proof = auth.make_hello_proof(&challenge_nonce)?;
    self
      .send_frame(
        handle,
        ctrl_tx,
        &SyncFrame::HandshakeReq {
          version: PROTO_VERSION,
          subspace: auth.local_subspace(),
          client_nonce,
          proof,
          scope_prefix: req.scope_prefix.clone(),
          mode: req.mode,
          conflict_policy: req.conflict_policy,
        },
      )
      .await?;

    loop {
      let frame_li = self.recv_frame_batch(handle, req.io_timeout).await?;
      for (_, frame) in frame_li {
        if let SyncFrame::HandshakeAck {
          accepted,
          server_subspace,
          server_proof,
          ..
        } = frame
        {
          if !accepted {
            return Err(Error::Auth);
          }
          let _ = auth.verify_peer(&client_nonce, server_subspace, &server_proof)?;
          return Ok(server_subspace);
        }
      }
    }
  }

  /// Non-blocking drain of all immediately available frames.
  pub fn try_recv_frame_batch(&mut self, handle: &MpShardHandle) -> Result<Vec<(u32, SyncFrame)>> {
    let mut out = Vec::new();
    while let Some(chunk) = handle.try_recv() {
      self.counter.record_wire_rx(chunk.data.len());
      for frame in self.mux.push_bytes(chunk.stream, chunk.data)? {
        out.push((chunk.stream, frame));
      }
    }
    Ok(out)
  }

  /// Closes the staging file, optionally verifies its whole-file BLAKE3 root on
  /// a worker thread, atomically promotes it to the target, and writes back the
  /// peer's mtime.
  ///
  /// `verify_root` is skipped only when every byte was individually checked
  /// against the authenticated chunk list. Verification is submitted to the
  /// `ComputePool` scan lane *before* the durability sync, so the hashing pass
  /// overlaps `fsync` and Core 0 never reads or hashes the staging file itself.
  /// On BLAKE3 mismatch the corrupt `.msync.part.*` staging file is removed,
  /// `rel_path` is invalidated in `self.cache`, the cleaned cache is persisted,
  /// and `DigestMismatch` is returned so tampered local baselines never slip
  /// through `(mtime, size)` collisions.
  pub(crate) async fn finalize_part(&mut self, req: FinalizeReq<'_>) -> Result<()> {
    let FinalizeReq {
      part_file,
      part_path,
      target_path,
      rel_path,
      expected_root,
      mtime_ns,
      verify_root,
    } = req;
    #[cfg(unix)]
    if let Err(err) = set_open_file_mtime(&part_file, mtime_ns) {
      let _ = async_remove_optional(part_path).await;
      return Err(err);
    }
    // Dispatch verification first so the scan-lane hashing of a large staging
    // file runs concurrently with the durability sync below instead of after
    // it. All chunk writes have completed before `finalize_part`, so the read
    // pass observes stable content; a failing sync still wins and aborts.
    let verify_job = if verify_root {
      let job_id = self.pool.next_id();
      if let Err(err) = self
        .pool
        .submit(ComputeTask::VerifyFileBlake3 {
          job_id,
          path: part_path.to_path_buf(),
          expected_root,
        })
        .await
      {
        let _ = async_remove_optional(part_path).await;
        return Err(err);
      }
      Some(job_id)
    } else {
      None
    };
    if let Err(err) = async_sync_part(part_file).await {
      let _ = async_remove_optional(part_path).await;
      return Err(err);
    }
    if let Some(job_id) = verify_job {
      let ComputeOutput::VerifyFileBlake3 { result, .. } = self.pool.recv_job(job_id).await? else {
        let _ = async_remove_optional(part_path).await;
        return Err(Error::Protocol);
      };
      if let Err(err) = result {
        let _ = async_remove_optional(part_path).await;
        self.cache.remove(rel_path);
        self.cache.ensure_state_lock(&self.root)?;
        let catalog = self.persist_catalog.then_some(&self.catalog);
        let _ = save_local_state(&self.root, &self.cache, &self.baseline, catalog).await;
        return Err(err);
      }
    }
    if let Err(err) = async_rename_part(part_path, target_path).await {
      let _ = async_remove_optional(part_path).await;
      return Err(err);
    }
    #[cfg(not(unix))]
    crate::pipeline::set_file_mtime(target_path, mtime_ns).await?;
    Ok(())
  }

  /// Prepares a staging file for a large-file download using `DeltaPlan`,
  /// returning `Ok(None)` when 100% of chunks were reused locally.
  pub async fn begin_delta_download(
    &mut self,
    _file_id: u32,
    remote: &CatalogEntry,
    plan: &DeltaPlan,
  ) -> Result<Option<ActiveFileDownload>> {
    let rel_path = remote.lengthy.entry.path.as_rel().to_owned();
    if !is_valid_sync_rel(&rel_path) {
      return Err(Error::PathEscape);
    }
    let target_path = rel_to_fs_path(&self.root, &rel_path)?;
    let part_path = part_path_for_target(&target_path, random_nonce()?)?;
    let src_path = if fs_metadata(&target_path).await.is_ok() {
      Some(target_path.as_path())
    } else {
      None
    };

    self.counter.reused_byte_cnt = self.counter.reused_byte_cnt.saturating_add(plan.reused_len);
    self.add_logical_progress(plan.reused_len);

    let part_file = async_prepare_part_with_reuse(
      src_path,
      &part_path,
      remote.lengthy.entry.payload_len,
      &plan.step_li,
    )
    .await?;

    let mut missing_idx_set = HashSet::with_capacity(plan.missing_index_li.len());
    for &idx in &plan.missing_index_li {
      missing_idx_set.insert(idx);
    }
    if missing_idx_set.is_empty() {
      let mut part_guard = PartGuard::new(part_path.clone());
      self
        .finalize_part(FinalizeReq {
          part_file,
          part_path: &part_path,
          target_path: &target_path,
          rel_path: &rel_path,
          expected_root: remote.lengthy.entry.payload_digest,
          mtime_ns: remote.lengthy.entry.timestamp.as_u64(),
          verify_root: true,
        })
        .await?;
      part_guard.disarm();
      return Ok(None);
    }

    let offset_li = Rc::clone(&remote.chunk_off_li);
    Ok(Some(ActiveFileDownload {
      willow_path: remote.lengthy.entry.path.clone(),
      rel_path,
      _part_guard: PartGuard::new(part_path.clone()),
      target_path,
      part_path,
      part_file,
      entry: remote.lengthy.entry.clone(),
      chunk_avg_len: remote.chunk_avg_len,
      chunks: DownloadChunks::Indexed {
        chunk_li: Rc::clone(&remote.chunk_li),
        offset_li,
        missing_idx_set,
      },
      root_trusted: plan.reused_len == 0,
      mtime_ns: remote.lengthy.entry.timestamp.as_u64(),
      last_rx_at: Instant::now(),
      last_retry_at: None,
      retry_cnt: 0,
      decompress_inflight_cnt: 0,
    }))
  }

  /// Prepares a staging file for a 0-RTT full-file download without prior
  /// signature exchange.
  pub async fn begin_full_download(
    &mut self,
    _file_id: u32,
    remote: &CatalogEntry,
  ) -> Result<ActiveFileDownload> {
    let rel_path = remote.lengthy.entry.path.as_rel().to_owned();
    if !is_valid_sync_rel(&rel_path) {
      return Err(Error::PathEscape);
    }
    let target_path = rel_to_fs_path(&self.root, &rel_path)?;
    let part_path = part_path_for_target(&target_path, random_nonce()?)?;
    let part_file =
      async_prepare_part_with_reuse(None, &part_path, remote.lengthy.entry.payload_len, &[])
        .await?;
    let est_chunks = if remote.chunk_avg_len > 0 {
      usize::try_from(remote.lengthy.entry.payload_len / u64::from(remote.chunk_avg_len))
        .unwrap_or(16)
        .saturating_add(4)
    } else {
      16
    };
    Ok(ActiveFileDownload {
      willow_path: remote.lengthy.entry.path.clone(),
      rel_path,
      _part_guard: PartGuard::new(part_path.clone()),
      target_path,
      part_path,
      part_file,
      entry: remote.lengthy.entry.clone(),
      chunk_avg_len: remote.chunk_avg_len,
      chunks: DownloadChunks::FullStream {
        received_idx_set: HashSet::with_capacity(est_chunks.min(4096)),
        received_byte_cnt: 0,
        received_meta_li: Vec::with_capacity(est_chunks.min(4096)),
      },
      root_trusted: false,
      mtime_ns: remote.lengthy.entry.timestamp.as_u64(),
      last_rx_at: Instant::now(),
      last_retry_at: None,
      retry_cnt: 0,
      decompress_inflight_cnt: 0,
    })
  }

  /// Collects stalled active downloads and pending signature exchanges and
  /// books one retry attempt for each.
  ///
  /// A download is stalled only when its own decompression queue is empty, so
  /// a slow chunk of another file cannot mask or delay its retry. A pending
  /// `GetSig` whose `ChunkSig` was lost is re-sent with the same backoff; after
  /// `MAX_EAGER_RETRY_CNT` attempts it surfaces `SigExpired` so the caller
  /// aborts instead of waiting for the session watchdog.
  pub(crate) fn stalled_retry_li(
    &mut self,
    srtt: Duration,
    pending_sig_map: &mut HashMap<u32, PendingSig>,
  ) -> Vec<StalledRetry> {
    let base = srtt.saturating_mul(4).max(RETRY_BASE_WAIT);
    let mut retry_li = Vec::new();
    let now = Instant::now();
    for (&file_id, active) in &mut self.active_dl_map {
      if active.retry_cnt >= MAX_EAGER_RETRY_CNT || active.decompress_inflight_cnt > 0 {
        continue;
      }
      let wait = base.saturating_mul(1u32 << active.retry_cnt.min(3));
      if active.last_rx_at.elapsed() < wait
        || active.last_retry_at.is_some_and(|t| t.elapsed() < wait)
      {
        continue;
      }
      let action = match &active.chunks {
        DownloadChunks::Indexed {
          chunk_li,
          missing_idx_set,
          ..
        } => {
          let mut missing_li: Vec<u32> = missing_idx_set.iter().copied().collect();
          missing_li.sort_unstable();
          StalledRetry::ChunkNeed {
            file_id,
            expected_root: active.entry.payload_digest,
            selection: ChunkSelection::from_missing(
              &missing_li,
              u32::try_from(chunk_li.len()).unwrap_or(u32::MAX),
            ),
          }
        }
        DownloadChunks::FullStream { .. } => StalledRetry::GetSig {
          file_id,
          expected_root: active.entry.payload_digest,
        },
      };
      active.last_retry_at = Some(now);
      active.retry_cnt = active.retry_cnt.saturating_add(1);
      retry_li.push(action);
    }
    retry_li.extend(stalled_sig_retry_li(pending_sig_map, base, now));
    retry_li
  }

  /// Dispatches retransmit and signature fallback frames for stalled downloads
  /// and pending `GetSig` exchanges (shared by client and server loops).
  pub(crate) async fn dispatch_stalled_retries(
    &mut self,
    handle: &MpShardHandle,
    ctrl_tx: u32,
    srtt: Duration,
    pending_sig_map: &mut HashMap<u32, PendingSig>,
  ) -> Result<()> {
    for action in self.stalled_retry_li(srtt, pending_sig_map) {
      match action {
        StalledRetry::ChunkNeed {
          file_id,
          expected_root,
          selection,
        } => {
          let req_id = self.alloc_req_id();
          self
            .send_frame(
              handle,
              ctrl_tx,
              &SyncFrame::ChunkNeed {
                req_id,
                file_id,
                expected_root,
                stream_class: StreamClass::Highspeed,
                retry: true,
                selection,
              },
            )
            .await?;
        }
        StalledRetry::GetSig {
          file_id,
          expected_root,
        } => {
          let Some(active) = self.active_dl_map.remove(&file_id) else {
            continue;
          };
          self.discard_early_data(file_id);
          let remote = CatalogEntry::live_with_avg(
            active.entry.clone(),
            active.entry.payload_len,
            active.chunk_avg_len,
            empty_chunk_li(),
          );
          pending_sig_map.insert(file_id, PendingSig::new(remote, StreamClass::Highspeed));
          let req_id = self.alloc_req_id();
          self
            .send_frame(
              handle,
              ctrl_tx,
              &SyncFrame::GetSig {
                req_id,
                file_id,
                expected_root,
              },
            )
            .await?;
        }
        StalledRetry::ResendSig {
          file_id,
          expected_root,
        } => {
          let req_id = self.alloc_req_id();
          self
            .send_frame(
              handle,
              ctrl_tx,
              &SyncFrame::GetSig {
                req_id,
                file_id,
                expected_root,
              },
            )
            .await?;
        }
        StalledRetry::SigExpired { file_id } => {
          pending_sig_map.remove(&file_id);
          return Err(Error::Timeout);
        }
      }
    }
    Ok(())
  }
  /// Compresses and sends a list of [`SyncEntryMeta`] as `ManifestBatch` frames
  /// partitioned by a 2 MiB raw-byte budget.
  pub async fn send_manifest_batch_li(
    &mut self,
    handle: &MpShardHandle,
    ctrl_stream: u32,
    meta_li: &[SyncEntryMeta],
    base_batch_id: u32,
  ) -> Result<()> {
    if meta_li.is_empty() {
      let raw = encode_manifest_list(&[])?;
      let job_id = self.pool.next_id();
      self
        .pool
        .submit(ComputeTask::CompressBlob {
          job_id,
          tag: base_batch_id,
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
          &SyncFrame::ManifestBatch {
            batch_id: base_batch_id,
            is_last: true,
            comp_type,
            payload,
          },
        )
        .await?;
      return Ok(());
    }

    let mut range_li: Vec<(usize, usize)> = Vec::new();
    let mut start = 0usize;
    let mut est_bytes = 16usize;
    for (idx, meta) in meta_li.iter().enumerate() {
      let item_bytes = 112 + meta.lengthy.entry.path.encoded_len();
      if idx > start && est_bytes.saturating_add(item_bytes) > MANIFEST_BATCH_BYTE_BUDGET {
        range_li.push((start, idx));
        start = idx;
        est_bytes = 16;
      }
      est_bytes = est_bytes.saturating_add(item_bytes);
    }
    if start < meta_li.len() {
      range_li.push((start, meta_li.len()));
    }

    let range_cnt = range_li.len();
    for (batch_idx, (lo, hi)) in range_li.into_iter().enumerate() {
      let batch_id = base_batch_id.wrapping_add(u32::try_from(batch_idx).unwrap_or(0));
      let is_last = batch_idx + 1 == range_cnt;
      let raw = encode_manifest_list(&meta_li[lo..hi])?;
      let job_id = self.pool.next_id();
      self
        .pool
        .submit(ComputeTask::CompressBlob {
          job_id,
          tag: batch_id,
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
          &SyncFrame::ManifestBatch {
            batch_id,
            is_last,
            comp_type,
            payload,
          },
        )
        .await?;
    }
    Ok(())
  }
}
