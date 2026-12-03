//! Single-file chunk streaming and signature exchange.

use super::*;

impl TransferCtx {
  #[expect(
    clippy::too_many_arguments,
    reason = "chunk streaming needs the connection, stream, file, and chunk indexes"
  )]
  pub async fn stream_file_chunk_li<L: AsyncLink<SlabPage> + 'static>(
    &mut self,
    conn: &HioMpConn<L>,
    out_stream: u32,
    req_id: u32,
    file_id: u32,
    entry: &CatalogEntry,
    index_li: &[u32],
  ) -> Result<()> {
    let handle = conn.handle();
    let rel = entry.lengthy.entry.path.as_rel();
    let fs_path = rel_to_fs_path(&self.root, rel)?;
    let file = open_opt().read(true).open(&fs_path).await?;
    // Large files are read front to back once; tell the kernel so readahead
    // can batch instead of treating every chunk as a random seek.
    if entry.lengthy.entry.payload_len >= LARGE_FILE_ADVISE_MIN
      && let Err(err) = file
        .advise(0, entry.lengthy.entry.payload_len, Advise::Sequential)
        .await
    {
      log::trace!("sequential advise skipped for {rel}: {err}");
    }
    let offset_li = &entry.chunk_off_li;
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
    remote.set_chunk_li(rc_chunk_li(chunk_vec));

    let path = remote.lengthy.entry.path.clone();
    let rel_owned = path.as_rel().to_owned();
    let (local_avg, local_cached) = if let Some(cur) = self
      .catalog
      .get(&path)
      .filter(|e| !e.tombstone && e.lengthy.is_complete())
    {
      (cur.chunk_avg_len, Rc::clone(&cur.chunk_li))
    } else if let Some(cached) = self.cache.get_entry(&rel_owned) {
      (cached.chunk_avg_len, cached.chunk_li)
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
}
