//! ChunkCache open/upsert/GC methods.

use super::{
  record::{encode_remove, encode_upsert},
  *,
};

type HotBlob = (Rc<[ChunkMeta]>, u128);

impl ChunkCache {
  /// Creates an empty in-memory cache; `upsert` keeps chunk lists resident
  /// until [`Self::checkpoint`] attaches a root directory.
  #[must_use]
  pub fn new() -> Self {
    Self::default()
  }

  /// Opens the cache at `root`, replaying any journal records left by a crash.
  ///
  /// Replayed state is checkpointed and the journal truncated so the next open
  /// is a single flat read. Chunk lists are not read here.
  pub fn open(root: &FsPath) -> Result<Self> {
    Self::open_with_lru_cap(root, DEFAULT_BLOB_LRU_CAP)
  }

  /// Opens the cache without creating, truncating or rewriting any state.
  ///
  /// Used by read-only sessions such as `--dry-run`: the journal is replayed
  /// in memory, the writer lock is never taken, and the clean-shutdown marker
  /// is left in place.
  pub fn open_read_only(root: &FsPath) -> Result<Self> {
    Self::open_inner(root, DEFAULT_BLOB_LRU_CAP, true)
  }

  /// Like [`Self::open`] with an explicit chunk-list LRU bound.
  pub fn open_with_lru_cap(root: &FsPath, lru_cap: usize) -> Result<Self> {
    Self::open_inner(root, lru_cap, false)
  }

  fn open_inner(root: &FsPath, lru_cap: usize, read_only: bool) -> Result<Self> {
    let index_path = Self::cache_path(root);
    // Durable state exists: take the single-writer lock before replaying or
    // self-healing so two processes cannot compact or truncate concurrently.
    // A fresh root stays untouched until the first save, keeping dry runs free
    // of `.msync/` side effects.
    let lock = if read_only || !root.join(STATE_DIR).is_dir() {
      None
    } else {
      let lock = StateLock::new(root);
      lock.ensure()?;
      Some(lock)
    };
    let raw = match fs::read(&index_path) {
      Ok(raw) => raw,
      Err(err) if err.kind() == ErrorKind::NotFound => Vec::new(),
      Err(err) => return Err(err.into()),
    };
    let mut cache = Self::from_bytes(&raw)?;
    cache.attach(root, lru_cap);
    {
      let mut io = cache.io.borrow_mut();
      io.lock = lock;
      io.read_only = read_only;
    }
    if let Some(replay) = {
      let io = cache.io.borrow();
      io.wal.as_ref().map(Wal::replay).transpose()?
    } {
      if replay.record_li.is_empty() {
        if replay.torn && !read_only {
          cache.truncate_journal()?;
        }
      } else {
        log::debug!(
          "replaying {} chunk cache journal records ({} durable bytes)",
          replay.record_li.len(),
          replay.good_len
        );
        for body in &replay.record_li {
          cache.apply_record(body);
        }
        if !read_only {
          cache.checkpoint(root)?;
        }
      }
    }
    if !read_only {
      cache.begin_session(root);
    }
    Ok(cache)
  }

  /// Durably records that this handle's session closed cleanly.
  ///
  /// The next open then skips the full orphan sweep that an unclean stop
  /// schedules, because no blob can have been left between its write and the
  /// referencing journal append.
  pub fn mark_clean_shutdown(root: &FsPath) -> Result<()> {
    write_clean_marker(root)
  }

  /// Consumes the clean-shutdown marker; its absence schedules one full sweep
  /// so the save path reclaims blobs orphaned by the crash.
  fn begin_session(&self, root: &FsPath) {
    match take_clean_marker(root) {
      Ok(true) => {}
      Ok(false) => self.mark_all_dirty(),
      Err(err) => {
        log::warn!("could not consume clean-shutdown marker: {err}");
        self.mark_all_dirty();
      }
    }
  }

  fn mark_all_dirty(&self) {
    self.io.borrow_mut().dirty_shard.extend(0..=u8::MAX);
  }

  /// Acquires the writer lock on demand (first save) and keeps it for the
  /// lifetime of this handle. Returns `Ok(())` when already held.
  ///
  /// # Errors
  ///
  /// Returns [`Error::StateLocked`] when another writer holds the lock.
  pub fn ensure_state_lock(&self, root: &FsPath) -> Result<()> {
    let mut io = self.io.borrow_mut();
    if io.read_only || io.lock.is_some() {
      return Ok(());
    }
    let lock = StateLock::new(root);
    lock.ensure()?;
    io.lock = Some(lock);
    Ok(())
  }

  /// Canonical index file path inside `<root>/.msync/`.
  #[must_use]
  pub fn cache_path(root: &FsPath) -> PathBuf {
    root.join(STATE_DIR).join(CACHE_FILE_NAME)
  }

  /// Journal file path inside `<root>/.msync/`.
  #[must_use]
  pub fn journal_path(root: &FsPath) -> PathBuf {
    root.join(STATE_DIR).join(JOURNAL_FILE_NAME)
  }

  /// Chunk blob directory inside `<root>/.msync/`.
  #[must_use]
  pub fn chunk_dir(root: &FsPath) -> PathBuf {
    root.join(STATE_DIR).join(CHUNK_BLOB_DIR)
  }

  /// Returns the cached entry regardless of mtime/size (used to detect delta
  /// baselines), hydrating its chunk list on demand.
  #[must_use]
  pub fn get_entry(&self, rel_path: &str) -> Option<FileChunkIndex> {
    let meta = *self.entry_map.get(rel_path)?;
    self.hydrate(rel_path, meta)
  }

  /// Returns the cached byte length without hydrating the chunk list blob.
  #[must_use]
  pub fn get_entry_size(&self, rel_path: &str) -> Option<u64> {
    self.entry_map.get(rel_path).map(|meta| meta.size)
  }

  /// Looks up a cached index only if `(mtime_ns, size, chunk_avg_len)` matches disk.
  #[must_use]
  pub fn get_if_fresh(&self, rel_path: &str, mtime_ns: u64, size: u64) -> Option<FileChunkIndex> {
    let meta = *self.entry_map.get(rel_path)?;
    let expected_avg = if size == 0 || size as usize <= SMALL_FILE_MAX {
      0
    } else {
      u32::try_from(adaptive_chunk_spec(size).1).unwrap_or(CHUNK_AVG_MAX as u32)
    };
    if meta.mtime_ns != mtime_ns || meta.size != size || meta.chunk_avg_len != expected_avg {
      return None;
    }
    self.hydrate(rel_path, meta)
  }

  /// Inserts or updates a file's cached chunk index.
  ///
  /// The chunk blob is persisted before the journal record, so replay never
  /// points at a missing or half-written list. IO failures degrade to a plain
  /// memory hit and are logged instead of aborting the sync.
  pub fn upsert(&mut self, rel_path: String, index: FileChunkIndex) {
    let chunk_cnt = u32::try_from(index.chunk_li.len()).unwrap_or(u32::MAX);
    let chunk_key = if index.chunk_li.is_empty() {
      0
    } else {
      blob_key(&index.chunk_li)
    };
    let meta = CacheMeta {
      mtime_ns: index.mtime_ns,
      size: index.size,
      chunk_avg_len: index.chunk_avg_len,
      root_digest: index.root_digest,
      chunk_key,
      chunk_cnt,
    };
    let prev_key = self
      .entry_map
      .get(&rel_path)
      .filter(|old| old.chunk_cnt > 0)
      .map(|old| old.chunk_key);
    let new_key = (meta.chunk_cnt > 0).then_some(meta.chunk_key);
    let body = encode_upsert(&rel_path, &meta);
    {
      let mut io = self.io.borrow_mut();
      if index.chunk_li.is_empty() {
        io.hot.remove(&rel_path);
      } else if io.read_only {
        // Keep the list hot for this session without touching `.msync/`.
        io.hot.insert(rel_path.clone(), index.chunk_li);
      } else if let Some(chunks_dir) = io.chunks_dir.clone() {
        match write_blob(&chunks_dir, chunk_key, &index.chunk_li) {
          Ok(()) => {
            io.hot.remove(&rel_path);
          }
          Err(err) => {
            log::warn!("failed to persist chunk list for {rel_path}: {err}");
            io.hot.insert(rel_path.clone(), index.chunk_li);
          }
        }
      } else {
        io.hot.insert(rel_path.clone(), index.chunk_li);
      }
      io.append(&body);
    }
    self.rekey(prev_key, new_key);
    self.entry_map.insert(rel_path, meta);
    self.maybe_compact();
  }

  /// Removes a file entry from the cache.
  pub fn remove(&mut self, rel_path: &str) {
    let Some(old) = self.entry_map.remove(rel_path) else {
      return;
    };
    self.rekey((old.chunk_cnt > 0).then_some(old.chunk_key), None);
    let body = encode_remove(rel_path);
    {
      let mut io = self.io.borrow_mut();
      io.hot.remove(rel_path);
      io.append(&body);
    }
    self.maybe_compact();
  }

  /// Deletes chunk blobs no longer referenced by any cache entry.
  ///
  /// A replaced file keeps its old blob until this sweep; `dry_run` counts the
  /// reclaimable blobs and bytes without touching them.
  pub fn gc(&self, root: &FsPath, dry_run: bool) -> Result<GcStats> {
    let stats = gc_dir(
      &Self::chunk_dir(root),
      self.key_ref_cnt.len(),
      |key| self.key_ref_cnt.contains_key(&key),
      None,
      dry_run,
    )?;
    if !dry_run {
      self.io.borrow_mut().dirty_shard.clear();
    }
    Ok(stats)
  }

  /// Sweeps only shards holding keys dereferenced since the last sweep.
  ///
  /// This is what a normal save uses: it visits the same orphan candidates as
  /// [`Self::gc`] while leaving untouched shards alone. `dry_run` only counts.
  pub fn gc_dirty(&self, root: &FsPath, dry_run: bool) -> Result<GcStats> {
    let shard_li = self.io.borrow().dirty_shard.clone();
    if shard_li.is_empty() {
      return Ok(GcStats {
        referenced_cnt: self.key_ref_cnt.len(),
        dry_run,
        ..GcStats::default()
      });
    }
    let stats = gc_dir(
      &Self::chunk_dir(root),
      self.key_ref_cnt.len(),
      |key| self.key_ref_cnt.contains_key(&key),
      Some(&shard_li),
      dry_run,
    )?;
    if !dry_run {
      self.io.borrow_mut().dirty_shard.clear();
    }
    Ok(stats)
  }

  /// Number of chunk lists loaded from disk since `open`.
  #[must_use]
  pub fn blob_load_cnt(&self) -> u64 {
    self
      .io
      .borrow()
      .blobs
      .as_ref()
      .map_or(0, BlobStore::load_cnt)
  }

  /// Chunk lists currently resident in the lazy LRU.
  #[must_use]
  pub fn lru_len(&self) -> usize {
    self
      .io
      .borrow()
      .blobs
      .as_ref()
      .map_or(0, BlobStore::lru_len)
  }

  /// Configured chunk-list LRU bound.
  #[must_use]
  pub fn lru_cap(&self) -> usize {
    self.io.borrow().blobs.as_ref().map_or(0, BlobStore::cap)
  }

  /// Compacts the index, writes any pending blobs, and truncates the journal.
  ///
  /// The checkpoint is durable before the journal is cleared, so a crash in
  /// between merely replays records that already match the checkpoint.
  pub fn checkpoint(&self, root: &FsPath) -> Result<()> {
    if self.io.borrow().read_only {
      return Ok(());
    }
    self.ensure_state_lock(root)?;
    let chunks_dir = Self::chunk_dir(root);
    let hot_li: Vec<HotBlob> = {
      let io = self.io.borrow();
      io.hot
        .iter()
        .filter_map(|(rel, chunk_li)| {
          self
            .entry_map
            .get(rel)
            .map(|meta| (Rc::clone(chunk_li), meta.chunk_key))
        })
        .collect()
    };
    for (chunk_li, key) in &hot_li {
      write_blob(&chunks_dir, *key, chunk_li)?;
    }
    write_atomic(&Self::cache_path(root), &self.to_bytes())?;
    {
      let mut io = self.io.borrow_mut();
      if let Some(wal) = io.wal.as_mut() {
        wal.truncate()?;
      }
      io.hot.clear();
    }
    Ok(())
  }

  fn attach(&mut self, root: &FsPath, lru_cap: usize) {
    let chunks_dir = Self::chunk_dir(root);
    let mut io = self.io.borrow_mut();
    io.root = Some(root.to_path_buf());
    io.chunks_dir = Some(chunks_dir.clone());
    io.wal = Some(Wal::new(Self::journal_path(root)));
    io.blobs = Some(BlobStore::new(chunks_dir, lru_cap));
  }

  fn truncate_journal(&self) -> Result<()> {
    let mut io = self.io.borrow_mut();
    if let Some(wal) = io.wal.as_mut() {
      wal.truncate()?;
    }
    Ok(())
  }

  fn hydrate(&self, rel_path: &str, meta: CacheMeta) -> Option<FileChunkIndex> {
    let chunk_li = if meta.chunk_cnt == 0 {
      empty_chunk_li()
    } else {
      let mut io = self.io.borrow_mut();
      let hot = io.hot.get(rel_path).map(Rc::clone);
      if let Some(chunk_li) = hot {
        chunk_li
      } else {
        let loaded = io.blobs.as_mut().map(|store| store.load(meta.chunk_key));
        match loaded {
          Some(Ok(Some(chunk_li))) => chunk_li,
          Some(Ok(None)) => {
            log::warn!("chunk list blob missing for {rel_path}; treating as uncached");
            return None;
          }
          Some(Err(err)) => {
            log::warn!("chunk list blob unreadable for {rel_path}: {err}");
            return None;
          }
          None => return None,
        }
      }
    };
    Some(FileChunkIndex {
      mtime_ns: meta.mtime_ns,
      size: meta.size,
      chunk_avg_len: meta.chunk_avg_len,
      root_digest: meta.root_digest,
      chunk_li,
    })
  }

  fn apply_record(&mut self, body: &[u8]) -> bool {
    let mut reader = Reader::new(body);
    let Ok(op) = reader.u8() else {
      return false;
    };
    match op {
      JOURNAL_OP_UPSERT => {
        let Ok(rel_path) = String::decode(&mut reader) else {
          return false;
        };
        let Ok(meta) = CacheMeta::decode(&mut reader) else {
          return false;
        };
        if !reader.is_empty() {
          return false;
        }
        self.apply_meta(rel_path, meta);
        true
      }
      JOURNAL_OP_REMOVE => {
        let Ok(rel_path) = String::decode(&mut reader) else {
          return false;
        };
        if !reader.is_empty() {
          return false;
        }
        let old = self.entry_map.remove(&rel_path);
        self.rekey(
          old
            .filter(|meta| meta.chunk_cnt > 0)
            .map(|meta| meta.chunk_key),
          None,
        );
        true
      }
      _ => false,
    }
  }

  fn apply_meta(&mut self, rel_path: String, meta: CacheMeta) {
    let prev_key = self
      .entry_map
      .get(&rel_path)
      .filter(|old| old.chunk_cnt > 0)
      .map(|old| old.chunk_key);
    let new_key = (meta.chunk_cnt > 0).then_some(meta.chunk_key);
    self.rekey(prev_key, new_key);
    self.entry_map.insert(rel_path, meta);
  }

  /// Updates live key counts and records shards whose last reference left.
  fn rekey(&mut self, prev: Option<u128>, next: Option<u128>) {
    if prev == next {
      return;
    }
    if let Some(key) = prev {
      let gone = match self.key_ref_cnt.get_mut(&key) {
        Some(cnt) if *cnt > 1 => {
          *cnt -= 1;
          false
        }
        Some(_) => {
          self.key_ref_cnt.remove(&key);
          true
        }
        None => false,
      };
      if gone {
        self.io.borrow_mut().dirty_shard.insert(shard_of_key(key));
      }
    }
    if let Some(key) = next {
      *self.key_ref_cnt.entry(key).or_insert(0) += 1;
    }
  }

  fn maybe_compact(&self) {
    let (over, root) = {
      let io = self.io.borrow();
      (
        !io.read_only && io.wal_bytes() > JOURNAL_COMPACT_BYTES,
        io.root.clone(),
      )
    };
    if !over {
      return;
    }
    let Some(root) = root else {
      return;
    };
    if let Err(err) = self.checkpoint(&root) {
      log::warn!("chunk cache checkpoint failed: {err}");
    }
  }
}
