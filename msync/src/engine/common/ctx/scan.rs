//! TransferCtx scan methods.

use super::*;

impl TransferCtx {
  /// Starts a parallel streaming directory tree walk overlapped with `ComputePool`.
  pub async fn start_scan_local_tree(
    &mut self,
    ignore_cfg: IgnoreConfig,
    subdir: Option<WillowPath>,
    subspace: SubspaceId,
  ) -> Result<ScanJob> {
    let filter = IgnoreFilter::new(&self.root, ignore_cfg)?;
    let (tx, rx) = mpsc::bounded_block_async::<ScanStreamMsg>(WALK_STREAM_CAP);
    let worker_filter = filter.clone();
    let threads = self.pool.worker_cnt();
    let handle = ThreadBuilder::new()
      .name("msync-walk".to_owned())
      .spawn(move || {
        worker_filter.stream_walk_parallel(subdir.as_ref(), threads, tx);
      })?;
    Ok(ScanJob {
      rx: Some(rx),
      handle: Some(handle),
      filter: Some(filter),
      subspace,
    })
  }

  async fn drain_one_chunk_job(
    &mut self,
    inflight: &mut HashSet<u64>,
    pending_meta: &mut HashMap<usize, ScannedFile>,
    subspace: SubspaceId,
    out: &mut Vec<LocalIndexedEntry>,
    first_err: &mut Option<Error>,
  ) -> Result<()> {
    let ComputeOutput::ChunkFile {
      job_id,
      idx: done_idx,
      result: chunk_res,
    } = self.pool.recv_any_in(inflight).await?
    else {
      return Err(Error::Protocol);
    };
    inflight.remove(&job_id);
    let Some(file) = pending_meta.remove(&done_idx) else {
      return Ok(());
    };
    match chunk_res {
      Ok((digest, chunk_avg_len, chunk_vec)) if first_err.is_none() => {
        let chunk_li = rc_chunk_li(chunk_vec);
        self.cache.upsert(
          file.rel_path.clone(),
          FileChunkIndex {
            mtime_ns: file.mtime_ns,
            size: file.size,
            chunk_avg_len,
            root_digest: digest,
            chunk_li: Rc::clone(&chunk_li),
          },
        );
        let entry = Entry::new(
          subspace,
          file.willow_path,
          Timestamp::new(file.mtime_ns),
          file.size,
          digest,
        );
        out.push(LocalIndexedEntry {
          rel_path: file.rel_path,
          entry: CatalogEntry::live_with_avg(entry, file.size, chunk_avg_len, chunk_li),
        });
      }
      Ok(_) => {}
      Err(err) => {
        if first_err.is_none() {
          *first_err = Some(err);
        }
      }
    }
    Ok(())
  }

  /// Consumes streaming [`ScanStreamMsg`] batches from [`ScanJob`] while
  /// simultaneously dispatching cache-miss files across `ComputePool` workers.
  pub async fn finish_scan_local_tree(
    &mut self,
    mut job: ScanJob,
  ) -> Result<(Vec<LocalIndexedEntry>, IgnoreFilter)> {
    let mut rx = job.rx.take().ok_or(Error::ChannelClosed)?;
    let mut filter = job.filter.take().ok_or(Error::ChannelClosed)?;
    let max_inflight = (self.pool.worker_cnt().saturating_mul(4)).clamp(8, JOB_QUEUE_CAP / 2);
    let mut inflight: HashSet<u64> = HashSet::with_capacity(max_inflight);
    let mut pending_meta: HashMap<usize, ScannedFile> = HashMap::with_capacity(max_inflight);
    let mut gi_map = HashMap::new();
    let mut out = Vec::new();
    let mut first_err: Option<Error> = None;
    let mut next_idx = 0usize;

    while let Ok(msg) = rx.recv().await {
      match msg {
        ScanStreamMsg::Gitignore { rel_dir, gi } => {
          gi_map.entry(rel_dir).or_insert(gi);
        }
        ScanStreamMsg::Err(err) => {
          if first_err.is_none() {
            first_err = Some(err);
          }
        }
        ScanStreamMsg::FileBatch(batch) => {
          if first_err.is_some() {
            continue;
          }
          for file in batch {
            if let Some(cached) = self
              .cache
              .get_if_fresh(&file.rel_path, file.mtime_ns, file.size)
            {
              let entry = Entry::new(
                job.subspace,
                file.willow_path,
                Timestamp::new(file.mtime_ns),
                file.size,
                cached.root_digest,
              );
              out.push(LocalIndexedEntry {
                rel_path: file.rel_path,
                entry: CatalogEntry::live_with_avg(
                  entry,
                  file.size,
                  cached.chunk_avg_len,
                  cached.chunk_li,
                ),
              });
              continue;
            }
            while inflight.len() >= max_inflight {
              self
                .drain_one_chunk_job(
                  &mut inflight,
                  &mut pending_meta,
                  job.subspace,
                  &mut out,
                  &mut first_err,
                )
                .await?;
            }
            if first_err.is_some() {
              break;
            }
            let idx = next_idx;
            next_idx += 1;
            let job_id = self.pool.next_id();
            let abs_path = file.abs_path.clone();
            pending_meta.insert(idx, file);
            self
              .pool
              .submit(ComputeTask::ChunkFile {
                job_id,
                idx,
                path: abs_path,
                avg_len: None,
              })
              .await?;
            inflight.insert(job_id);
          }
        }
        ScanStreamMsg::Done => break,
      }
    }
    drop(rx);
    if let Some(handle) = job.handle.take() {
      let _ = handle.join();
    }
    while !inflight.is_empty() {
      self
        .drain_one_chunk_job(
          &mut inflight,
          &mut pending_meta,
          job.subspace,
          &mut out,
          &mut first_err,
        )
        .await?;
    }
    if let Some(err) = first_err {
      return Err(err);
    }
    filter.set_gi_cache(gi_map);
    self.ignore_filter = Some(filter.clone());
    Ok((out, filter))
  }

  /// Scans the local directory tree and hashes cache-miss files on `ComputePool`.
  pub async fn scan_local_tree(
    &mut self,
    ignore_cfg: IgnoreConfig,
    subdir: Option<WillowPath>,
    subspace: SubspaceId,
  ) -> Result<(Vec<LocalIndexedEntry>, IgnoreFilter)> {
    let job = self
      .start_scan_local_tree(ignore_cfg, subdir, subspace)
      .await?;
    self.finish_scan_local_tree(job).await
  }

  /// Folds finished local scan entries into the catalog and optionally generates
  /// deletion tombstones for baseline paths absent from the scan.
  pub(crate) fn apply_local_scan(
    &mut self,
    indexed_li: Vec<LocalIndexedEntry>,
    ignore_filter: &IgnoreFilter,
    subdir: Option<&WillowPath>,
    local_subspace: SubspaceId,
    collect_deleted: bool,
  ) {
    let mut seen_rel = if collect_deleted {
      HashSet::with_capacity(indexed_li.len())
    } else {
      HashSet::new()
    };
    let mut entry_li = Vec::with_capacity(indexed_li.len());
    for item in indexed_li {
      if collect_deleted {
        seen_rel.insert(item.rel_path);
      }
      entry_li.push(item.entry);
    }
    self.merge_scanned_catalog(entry_li);
    if collect_deleted {
      self.run_baseline_delete(ignore_filter, subdir, &seen_rel, local_subspace);
    }
  }
}
