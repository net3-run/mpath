//! TransferCtx ids methods.

use super::*;

impl TransferCtx {
  pub async fn init(
    root: PathBuf,
    pool: ComputePool,
    upload_limit_kbps: u64,
    read_only: bool,
  ) -> Result<Self> {
    let (cache, baseline, warm_catalog) = load_local_state(&root, read_only).await?;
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
  pub fn sync_net_speed<L: AsyncLink<SlabPage> + 'static>(&self, conn: &HioMpConn<L>) {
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
}
