use std::{
  mem,
  path::{Path as FsPath, PathBuf},
  sync::Arc,
  time::Duration,
};

use compio::{
  fs::{File, metadata as fs_metadata},
  time::timeout,
};
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use mpath_compio::{CompioMpConn, MpShardHandle, SlabPage};
use mpath_core::SessionStats;
use mpath_link::AsyncLink;

use crate::{
  Error, Result,
  catalog::{CatalogEntry, SyncCatalog},
  chunk::{ChunkCache, DeltaPlan},
  engine::common::{
    ActiveFileDownload, EarlyDataFrame, TransferCounter, UploadPacer, load_local_state, now_ns,
    random_nonce, save_local_state,
  },
  ignore::{IgnoreConfig, IgnoreFilter},
  model::{Path as WillowPath, PayloadDigest, SubspaceId},
  pipeline::{
    ComputeOutput, ComputePool, ComputeTask, LocalIndexedEntry, async_prepare_part_with_reuse,
    async_remove_optional, async_rename_part, async_sync_part, is_valid_sync_rel,
  },
  proto::{StreamFrameMux, SyncEntryMeta, SyncFrame, encode_manifest_list, encode_wire_frame},
  space::{BaselineMap, make_part_path, rel_to_fs_path_cached, willow_to_rel_path},
};

const NET_SPEED_WARM_WIRE_MIN: u64 = 256 * 1024;

/// Shared session state owning the pinned `ComputePool`, catalog, caches,
/// counters, pacer, and active staging downloads.
pub struct TransferCtx {
  pub root: PathBuf,
  pub pool: ComputePool,
  pub catalog: SyncCatalog,
  pub cache: ChunkCache,
  pub baseline: BaselineMap,
  pub ignore_filter: Option<IgnoreFilter>,
  pub counter: TransferCounter,
  pub pacer: UploadPacer,
  pub mux: StreamFrameMux,
  pub active_dl_map: HashMap<WillowPath, ActiveFileDownload>,
  pub early_data_map: HashMap<WillowPath, Vec<EarlyDataFrame>>,
  pub early_data_bytes: usize,
  pub remote_meta_map: HashMap<WillowPath, CatalogEntry>,
  pub created_dir_set: HashSet<PathBuf>,
  pub verified_dir_set: HashSet<PathBuf>,
  pub next_req_id: u32,
}

impl TransferCtx {
  /// Initializes state and loads persisted `ChunkCache` + `BaselineMap`.
  pub async fn init(root: PathBuf, pool: ComputePool, upload_limit_kbps: u64) -> Result<Self> {
    let (cache, baseline) = load_local_state(&root).await?;
    Ok(Self {
      root,
      pool,
      catalog: SyncCatalog::new(),
      cache,
      baseline,
      ignore_filter: None,
      counter: TransferCounter::default(),
      pacer: UploadPacer::new(upload_limit_kbps),
      mux: StreamFrameMux::new(),
      active_dl_map: HashMap::new(),
      early_data_map: HashMap::new(),
      early_data_bytes: 0,
      remote_meta_map: HashMap::new(),
      created_dir_set: HashSet::new(),
      verified_dir_set: HashSet::new(),
      next_req_id: 1,
    })
  }

  /// Propagates warmed transport throughput into the `ComputePool` compressor,
  /// keeping cold-start control frames from dragging `autozstd` down to Level 19.
  pub fn sync_net_speed<L: AsyncLink<SlabPage> + 'static>(&self, conn: &CompioMpConn<L>) {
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

  /// Propagates the live driver-published wire throughput from `handle` into `ComputePool`.
  pub fn sync_shard_net_speed(&self, handle: &MpShardHandle) {
    if self.counter.wire_byte_cnt < NET_SPEED_WARM_WIRE_MIN {
      return;
    }
    let bps = handle.wire_rate_bps();
    if bps > 0 {
      self.pool.set_net_speed_bps(bps);
    }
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

  /// Persists `ChunkCache` and `BaselineMap` atomically.
  pub async fn save_local_state(&self) -> Result<()> {
    save_local_state(&self.root, &self.cache, &self.baseline).await
  }

  /// Starts an asynchronous local directory tree scan on `ComputePool`.
  pub async fn start_scan_local_tree(
    &mut self,
    ignore_cfg: IgnoreConfig,
    subdir: Option<WillowPath>,
    subspace: SubspaceId,
  ) -> Result<u64> {
    let job_id = self.pool.next_id();
    self
      .pool
      .submit(ComputeTask::ScanTree {
        job_id,
        root: self.root.clone(),
        subdir,
        ignore_cfg,
        subspace,
        cache: mem::take(&mut self.cache),
      })
      .await?;
    Ok(job_id)
  }

  /// Awaits a previously started [`Self::start_scan_local_tree`] job and
  /// updates `cache` + `ignore_filter`.
  pub async fn finish_scan_local_tree(
    &mut self,
    job_id: u64,
  ) -> Result<(Vec<LocalIndexedEntry>, IgnoreFilter)> {
    let ComputeOutput::ScanTree { cache, result, .. } = self.pool.recv_job(job_id).await? else {
      return Err(Error::Protocol);
    };
    self.cache = cache;
    let (entry_li, filter) = result?;
    self.ignore_filter = Some(filter.clone());
    Ok((entry_li, filter))
  }

  /// Scans the local directory tree on `ComputePool` and returns indexed entries
  /// alongside a preloaded [`IgnoreFilter`] with zero Core-0 `std::fs`.
  pub async fn scan_local_tree(
    &mut self,
    ignore_cfg: IgnoreConfig,
    subdir: Option<WillowPath>,
    subspace: SubspaceId,
  ) -> Result<(Vec<LocalIndexedEntry>, IgnoreFilter)> {
    let job_id = self
      .start_scan_local_tree(ignore_cfg, subdir, subspace)
      .await?;
    self.finish_scan_local_tree(job_id).await
  }

  /// Computes baseline deletion tombstones on `ComputePool` and inserts them
  /// into `self.catalog`.
  pub async fn run_baseline_delete(
    &mut self,
    filter: &IgnoreFilter,
    subdir: Option<WillowPath>,
    seen_rel: HashSet<String>,
    subspace: SubspaceId,
  ) -> Result<()> {
    let job_id = self.pool.next_id();
    self
      .pool
      .submit(ComputeTask::BaselineDelete {
        job_id,
        filter: filter.clone(),
        subdir,
        baseline: self.baseline.clone(),
        seen_rel,
        subspace,
        ts_ns: now_ns(),
      })
      .await?;
    let ComputeOutput::BaselineDelete { tombstone_li, .. } = self.pool.recv_job(job_id).await?
    else {
      return Err(Error::Protocol);
    };
    for tombstone in tombstone_li {
      self.catalog.put(tombstone);
    }
    Ok(())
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
    for frame in self.mux.push(first.stream, &first.data)? {
      out.push((first.stream, frame));
    }
    while let Some(chunk) = handle.try_recv() {
      self.counter.record_wire_rx(chunk.data.len());
      for frame in self.mux.push(chunk.stream, &chunk.data)? {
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
      for frame in self.mux.push(chunk.stream, &chunk.data)? {
        out.push((chunk.stream, frame));
      }
    }
    Ok(out)
  }

  /// Verifies a finalized file's full BLAKE3 root on the pinned `ComputePool`.
  pub async fn verify_staged_file(
    &mut self,
    path: &FsPath,
    expected_root: PayloadDigest,
  ) -> Result<()> {
    let job_id = self.pool.next_id();
    self
      .pool
      .submit(ComputeTask::VerifyFileRoot {
        job_id,
        path: path.to_path_buf(),
        expected_root,
      })
      .await?;
    let ComputeOutput::VerifyFileRoot { result, .. } = self.pool.recv_job(job_id).await? else {
      return Err(Error::Protocol);
    };
    result
  }

  /// Flushes, verifies BLAKE3 root on `part_path`, removes staging on failure,
  /// and atomically promotes to `target_path`.
  pub(crate) async fn finalize_verified_part(
    &mut self,
    part_file: File,
    part_path: &FsPath,
    target_path: &FsPath,
    expected_root: PayloadDigest,
  ) -> Result<()> {
    async_sync_part(part_file).await?;
    if let Err(err) = self.verify_staged_file(part_path, expected_root).await {
      let _ = async_remove_optional(part_path).await;
      return Err(err);
    }
    async_rename_part(part_path, target_path).await
  }

  /// Prepares a staging file for a large-file download using `DeltaPlan`,
  /// returning `Ok(None)` when 100% of chunks were reused locally.
  pub async fn begin_delta_download(
    &mut self,
    remote: &CatalogEntry,
    plan: &DeltaPlan,
  ) -> Result<Option<ActiveFileDownload>> {
    let rel_path = willow_to_rel_path(&remote.lengthy.entry.path);
    if !is_valid_sync_rel(&rel_path) {
      return Err(Error::PathEscape);
    }
    let target_path = rel_to_fs_path_cached(&self.root, &rel_path, &mut self.verified_dir_set)?;
    let part_path = make_part_path(&self.root, &rel_path, random_nonce()?)?;
    let src_path = if fs_metadata(&target_path).await.is_ok() {
      Some(target_path.as_path())
    } else {
      None
    };

    self.counter.reused_byte_cnt = self.counter.reused_byte_cnt.saturating_add(plan.reused_len);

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
      self
        .finalize_verified_part(
          part_file,
          &part_path,
          &target_path,
          remote.lengthy.entry.payload_digest,
        )
        .await?;
      return Ok(None);
    }

    Ok(Some(ActiveFileDownload {
      willow_path: remote.lengthy.entry.path.clone(),
      rel_path,
      target_path,
      part_path,
      part_file,
      entry: remote.lengthy.entry.clone(),
      chunk_li: Arc::clone(&remote.chunk_li),
      missing_idx_set,
      mtime_ns: remote.lengthy.entry.timestamp.as_u64(),
    }))
  }

  /// Compresses and sends a list of [`SyncEntryMeta`] as `ManifestBatch` frames.
  pub async fn send_manifest_batch_li(
    &mut self,
    handle: &MpShardHandle,
    ctrl_stream: u32,
    meta_li: &[SyncEntryMeta],
    base_batch_id: u32,
  ) -> Result<()> {
    const BATCH_ENTRY_MAX: usize = 256;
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

    let chunk_cnt = meta_li.len().div_ceil(BATCH_ENTRY_MAX);
    for (idx, slice) in meta_li.chunks(BATCH_ENTRY_MAX).enumerate() {
      let batch_id = base_batch_id.wrapping_add(u32::try_from(idx).unwrap_or(0));
      let is_last = idx + 1 == chunk_cnt;
      let raw = encode_manifest_list(slice)?;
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
