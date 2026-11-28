use std::{
  cell::Cell,
  mem,
  path::{Path as FsPath, PathBuf},
  rc::Rc,
  thread::{Builder as ThreadBuilder, JoinHandle},
  time::{Duration, Instant},
};

use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use mpath_core::SessionStats;
use mpath_link::AsyncLink;
use mpath_qio::{MpShardHandle, QioMpConn, SlabPage};
use qio::{
  chan::{AsyncRx, mpsc},
  fs::{File, metadata as fs_metadata},
  time::timeout,
};

use crate::{
  Error, Result,
  catalog::{CatalogEntry, SyncCatalog},
  chunk::{ChunkCache, DeltaPlan, FileChunkIndex, rc_chunk_li},
  engine::common::{
    ActiveFileDownload, DownloadChunks, EarlyDataFrame, MAX_EAGER_RETRY_CNT, PartGuard, PendingSig,
    RETRY_BASE_WAIT, StalledRetry, TransferCounter, UploadPacer, load_local_state, now_ns,
    random_nonce, save_local_state,
  },
  ignore::{IgnoreConfig, IgnoreFilter, STATE_DIR, ScanStreamMsg, ScannedFile},
  model::{Entry, Path as WillowPath, PayloadDigest, SubspaceId, Timestamp},
  pipeline::{
    ComputeOutput, ComputePool, ComputeTask, JOB_QUEUE_CAP, LocalIndexedEntry,
    apply_baseline_delete, async_prepare_part_with_reuse, async_remove_optional, async_rename_part,
    async_sync_part, is_valid_sync_rel, set_open_file_mtime,
  },
  proto::{
    ChunkSelection, StreamFrameMux, SyncEntryMeta, SyncFrame, encode_manifest_list,
    encode_wire_frame,
  },
  space::{BaselineMap, part_path_for_target, rel_to_fs_path_cached},
};

const NET_SPEED_WARM_WIRE_MIN: u64 = 256 * 1024;
const WALK_STREAM_CAP: usize = 256;
const MANIFEST_BATCH_BYTE_BUDGET: usize = 2 * 1024 * 1024;

/// Handle returned by [`TransferCtx::start_scan_local_tree`] tying a streaming
/// parallel directory walk to its target Willow subspace.
pub struct ScanJob {
  rx: Option<AsyncRx<mpsc::Ring<ScanStreamMsg>>>,
  handle: Option<JoinHandle<()>>,
  filter: Option<IgnoreFilter>,
  subspace: SubspaceId,
}

impl Drop for ScanJob {
  fn drop(&mut self) {
    // Drop receiver before joining so a blocked walker unblocks and exits immediately.
    self.rx.take();
    if let Some(handle) = self.handle.take() {
      let _ = handle.join();
    }
  }
}

/// Parameters for promoting a fully written staging file to its final path.
pub(crate) struct FinalizeReq<'a> {
  pub part_file: File,
  pub part_path: &'a FsPath,
  pub target_path: &'a FsPath,
  pub rel_path: &'a str,
  pub expected_root: PayloadDigest,
  pub mtime_ns: u64,
  /// `false` skips the whole-file BLAKE3 re-read when every chunk digest was
  /// already checked against the authenticated chunk list.
  pub verify_root: bool,
}

/// Shared session state owning the pinned `ComputePool`, catalog, caches,
/// counters, pacer, and active staging downloads.
pub struct TransferCtx {
  pub root: PathBuf,
  pub pool: ComputePool,
  pub catalog: SyncCatalog,
  /// Warm checkpoint awaiting the first full-tree scan; a scoped or watch
  /// session never adopts it.
  warm_catalog: SyncCatalog,
  /// Whether the session catalog covers the whole tree and may be persisted.
  persist_catalog: bool,
  pub cache: ChunkCache,
  pub baseline: BaselineMap,
  pub ignore_filter: Option<IgnoreFilter>,
  pub counter: TransferCounter,
  pub pacer: UploadPacer,
  pub mux: StreamFrameMux,
  pub active_dl_map: HashMap<u32, ActiveFileDownload>,
  pub early_data_map: HashMap<u32, Vec<EarlyDataFrame>>,
  pub early_data_bytes: usize,
  /// Total buffered early frames (bounds zero-byte frame floods).
  pub early_data_frame_cnt: usize,
  pub remote_meta_map: HashMap<WillowPath, CatalogEntry>,
  local_id_to_path: HashMap<u32, WillowPath>,
  path_to_local_id: HashMap<WillowPath, u32>,
  next_local_file_id: u32,
  remote_id_to_path: HashMap<u32, WillowPath>,
  path_to_remote_id: HashMap<WillowPath, u32>,
  pub created_dir_set: HashSet<PathBuf>,
  pub verified_dir_set: HashSet<PathBuf>,
  pub next_req_id: u32,
  pub logical_progress: Rc<Cell<u64>>,
}

impl TransferCtx {
  /// Initializes state and loads persisted `ChunkCache` + `BaselineMap`.
  ///
  /// The writer lock is created lazily on the first save, so a dry run or a
  /// read-only session leaves the sync root untouched.
  pub async fn init(root: PathBuf, pool: ComputePool, upload_limit_kbps: u64) -> Result<Self> {
    let (cache, baseline, warm_catalog) = load_local_state(&root).await?;
    Ok(Self {
      root,
      pool,
      catalog: SyncCatalog::new(),
      warm_catalog,
      persist_catalog: false,
      cache,
      baseline,
      ignore_filter: None,
      counter: TransferCounter::default(),
      pacer: UploadPacer::new(upload_limit_kbps),
      mux: StreamFrameMux::new(),
      active_dl_map: HashMap::new(),
      early_data_map: HashMap::new(),
      early_data_bytes: 0,
      early_data_frame_cnt: 0,
      remote_meta_map: HashMap::new(),
      local_id_to_path: HashMap::new(),
      path_to_local_id: HashMap::new(),
      next_local_file_id: 1,
      remote_id_to_path: HashMap::new(),
      path_to_remote_id: HashMap::new(),
      created_dir_set: HashSet::new(),
      verified_dir_set: HashSet::new(),
      next_req_id: 1,
      logical_progress: Rc::new(Cell::new(0)),
    })
  }

  /// Increments the shared logical byte progress counter (reused, packed, or chunk bytes).
  #[inline]
  pub fn add_logical_progress(&self, byte_cnt: u64) {
    self
      .logical_progress
      .set(self.logical_progress.get().saturating_add(byte_cnt));
  }

  /// Allocates or returns the stable session `file_id` for a locally offered `path`.
  pub fn alloc_local_file_id(&mut self, path: &WillowPath) -> u32 {
    if let Some(&id) = self.path_to_local_id.get(path) {
      return id;
    }
    let id = self.next_local_file_id.max(1);
    self.next_local_file_id = id.wrapping_add(1).max(1);
    self.path_to_local_id.insert(path.clone(), id);
    self.local_id_to_path.insert(id, path.clone());
    id
  }

  /// Looks up a locally offered path by session `file_id`.
  #[must_use]
  pub fn local_path_by_id(&self, file_id: u32) -> Option<&WillowPath> {
    self.local_id_to_path.get(&file_id)
  }

  /// Registers a peer-assigned remote `file_id` for `path`.
  pub fn register_remote_file_id(&mut self, file_id: u32, path: WillowPath) {
    if let Some(prev_path) = self.remote_id_to_path.insert(file_id, path.clone())
      && prev_path != path
    {
      self.path_to_remote_id.remove(&prev_path);
    }
    self.path_to_remote_id.insert(path, file_id);
  }

  /// Looks up a remote path by peer-assigned `file_id`.
  #[must_use]
  pub fn remote_path_by_id(&self, file_id: u32) -> Option<&WillowPath> {
    self.remote_id_to_path.get(&file_id)
  }

  /// Looks up a peer-assigned `file_id` by canonical path.
  #[must_use]
  pub fn remote_id_by_path(&self, path: &WillowPath) -> Option<u32> {
    self.path_to_remote_id.get(path).copied()
  }

  /// Propagates warmed transport throughput into the `ComputePool` compressor,
  /// keeping cold-start control frames from dragging `autozstd` down to Level 19.
  pub fn sync_net_speed<L: AsyncLink<SlabPage> + 'static>(&self, conn: &QioMpConn<L>) {
    self.sync_net_speed_stat(&conn.stats());
  }

  /// Propagates a warmed [`SessionStats`] throughput sample into `ComputePool`.
  pub fn sync_net_speed_stat(&self, st: &SessionStats) {
    if self.counter.wire_byte_cnt < NET_SPEED_WARM_WIRE_MIN {
      return;
    }
    let bps = if st.delivery_rate_bps > 0 {
      st.delivery_rate_bps
    } else {
      st.pacing_rate_bps / 2
    };
    self.pool.set_net_speed_bps(bps);
  }

  /// Returns `true` if `rel` matches local ignore rules (when loaded).
  #[must_use]
  pub fn is_ignored_rel(&self, rel: &str) -> bool {
    self
      .ignore_filter
      .as_ref()
      .is_some_and(|filter| filter.is_ignored(rel, false))
  }

  /// Allocates the next protocol request identifier.
  pub fn alloc_req_id(&mut self) -> u32 {
    let id = self.next_req_id;
    self.next_req_id = self.next_req_id.wrapping_add(1);
    id
  }

  /// Adopts the warm `.msync/catalog.bin` checkpoint for this session.
  ///
  /// Only a full-tree session may reuse and rewrite the checkpoint: a scoped
  /// (`subdir`) or watch session holds a partial or peer-acknowledged view that
  /// would otherwise overwrite the whole-tree snapshot.
  pub fn adopt_warm_catalog(&mut self, full_tree: bool) {
    self.persist_catalog = full_tree;
    if full_tree {
      self.catalog = mem::take(&mut self.warm_catalog);
    }
  }

  /// Folds the fresh local scan into the session catalog.
  ///
  /// A warm catalog keeps every entry that still matches the scan without
  /// reindexing; a cold one just absorbs the scan. Changed and vanished paths
  /// are journaled so the next save trims the checkpoint.
  pub fn merge_scanned_catalog(&mut self, entry_li: Vec<CatalogEntry>) {
    let merge = self.catalog.merge_scan(entry_li);
    log::debug!(
      "catalog scan merge: reused {}, added {}, dropped {}",
      merge.reused_cnt,
      merge.added_cnt,
      merge.dropped_cnt
    );
  }

  /// Persists `ChunkCache`, `BaselineMap`, and the whole-tree catalog.
  ///
  /// Acquires the writer lock on first use so a competing writer fails here
  /// instead of silently overwriting this session's cache.
  pub async fn save_local_state(&self) -> Result<()> {
    self.cache.ensure_state_lock(&self.root)?;
    let catalog = self.persist_catalog.then_some(&self.catalog);
    save_local_state(&self.root, &self.cache, &self.baseline, catalog).await
  }

  /// Saves state and records a clean shutdown so the next session can skip the
  /// full crash-orphan sweep.
  pub async fn finish_local_state(&self) -> Result<()> {
    self.save_local_state().await?;
    self.mark_clean_shutdown()
  }

  /// Records a clean shutdown without rewriting unchanged state.
  ///
  /// Skipped when the root has no `.msync/` yet: a session that never wrote
  /// state must not create it (dry runs and untouched destinations stay clean).
  pub fn mark_clean_shutdown(&self) -> Result<()> {
    if !self.root.join(STATE_DIR).is_dir() {
      return Ok(());
    }
    ChunkCache::mark_clean_shutdown(&self.root)
  }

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
    let rx = job.rx.take().ok_or(Error::ChannelClosed)?;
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
    let mut out = Vec::new();
    self.counter.record_wire_rx(first.data.len());
    for frame in self.mux.push_bytes(first.stream, first.data)? {
      out.push((first.stream, frame));
    }
    while let Some(chunk) = handle.try_recv() {
      self.counter.record_wire_rx(chunk.data.len());
      for frame in self.mux.push_bytes(chunk.stream, chunk.data)? {
        out.push((chunk.stream, frame));
      }
    }
    Ok(out)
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
    let target_path = rel_to_fs_path_cached(&self.root, &rel_path, &mut self.verified_dir_set)?;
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
    let target_path = rel_to_fs_path_cached(&self.root, &rel_path, &mut self.verified_dir_set)?;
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

/// Re-sends or expires pending `GetSig` exchanges that never produced a
/// `ChunkSig`, using the same exponential backoff as active downloads.
fn stalled_sig_retry_li(
  pending_sig_map: &mut HashMap<u32, PendingSig>,
  base: Duration,
  now: Instant,
) -> Vec<StalledRetry> {
  let mut retry_li = Vec::new();
  for (&file_id, pending) in pending_sig_map.iter_mut() {
    let wait = base.saturating_mul(1u32 << pending.retry_cnt.min(3));
    if pending.sent_at.elapsed() < wait {
      continue;
    }
    if pending.retry_cnt >= MAX_EAGER_RETRY_CNT {
      retry_li.push(StalledRetry::SigExpired { file_id });
      continue;
    }
    pending.sent_at = now;
    pending.retry_cnt = pending.retry_cnt.saturating_add(1);
    retry_li.push(StalledRetry::ResendSig {
      file_id,
      expected_root: pending.remote.lengthy.entry.payload_digest,
    });
  }
  retry_li
}

#[cfg(test)]
mod tests {
  use std::time::Duration;

  use mpath_core::StreamClass;

  use super::*;
  use crate::chunk::empty_chunk_li;

  fn pending_sig(sent_at: Instant, retry_cnt: u8) -> PendingSig {
    let entry = Entry::new(
      SubspaceId::MIN,
      WillowPath::parse("a.bin").expect("valid path"),
      Timestamp::new(0),
      10,
      PayloadDigest::ZERO,
    );
    let mut pending = PendingSig::new(
      CatalogEntry::live(entry, 10, empty_chunk_li()),
      StreamClass::Highspeed,
    );
    pending.sent_at = sent_at;
    pending.retry_cnt = retry_cnt;
    pending
  }

  #[test]
  fn stalled_get_sig_is_resent_with_backoff() {
    let now = Instant::now();
    let base = Duration::from_millis(100);
    let mut map = HashMap::new();
    map.insert(7, pending_sig(now - Duration::from_secs(5), 0));

    let retry_li = stalled_sig_retry_li(&mut map, base, now);
    assert!(matches!(
      retry_li.as_slice(),
      [StalledRetry::ResendSig { file_id: 7, .. }]
    ));
    assert_eq!(map[&7].retry_cnt, 1);
    assert_eq!(map[&7].sent_at, now);
    // A fresh send timestamp suppresses the next scan.
    assert!(stalled_sig_retry_li(&mut map, base, now).is_empty());
  }

  #[test]
  fn exhausted_get_sig_expires() {
    let now = Instant::now();
    let mut map = HashMap::new();
    map.insert(
      9,
      pending_sig(now - Duration::from_secs(5), MAX_EAGER_RETRY_CNT),
    );
    let retry_li = stalled_sig_retry_li(&mut map, Duration::from_millis(100), now);
    assert!(matches!(
      retry_li.as_slice(),
      [StalledRetry::SigExpired { file_id: 9 }]
    ));
  }
}
