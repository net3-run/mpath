//! Durable catalog checkpoint and delta-journal persistence.

use super::{
  codec::{catalog_entry_len, encode_remove_record, encode_upsert_record},
  *,
};

impl SyncCatalog {
  /// Canonical checkpoint path inside `<root>/.msync/`.
  #[must_use]
  pub fn catalog_path(root: &FsPath) -> PathBuf {
    root.join(STATE_DIR).join(CATALOG_FILE_NAME)
  }

  /// Delta journal path inside `<root>/.msync/`.
  #[must_use]
  pub fn journal_path(root: &FsPath) -> PathBuf {
    root.join(STATE_DIR).join(CATALOG_LOG_NAME)
  }

  /// Serializes every entry in reconciliation order with an integrity tail.
  #[must_use]
  pub fn to_bytes(&self) -> Vec<u8> {
    let cnt = self.entries.len();
    let mut cap = CATALOG_MAGIC.len() + 1 + varint::encoded_len(cnt as u64) + STATE_TAIL_LEN + 16;
    for item in &self.entries {
      cap += catalog_entry_len(item);
    }
    let res = mpath_codec::encode_vec_uninit(cap, |w| {
      w.buf(&CATALOG_MAGIC)?;
      w.u8(CATALOG_VERSION)?;
      w.varint(cnt as u64)?;
      for item in &self.entries {
        item.encode(w)?;
      }
      Ok(())
    });
    debug_assert!(res.is_ok(), "SyncCatalog::to_bytes exceeded reserved cap");
    seal_state(res.unwrap_or_default())
  }

  /// Deserializes a checkpoint, rejecting truncation and bad integrity tails.
  pub fn from_bytes(raw: &[u8]) -> Result<Self> {
    if raw.is_empty() {
      return Ok(Self::new());
    }
    let body = open_state(raw)?;
    if body.is_empty() {
      return Ok(Self::new());
    }
    let mut reader = Reader::new(body);
    let magic: [u8; 4] = reader.array()?;
    if magic != CATALOG_MAGIC {
      return Err(Error::Protocol);
    }
    if reader.u8()? != CATALOG_VERSION {
      return Ok(Self::new());
    }
    let cnt = usize::try_from(reader.varint()?).map_err(|_| CodecError::Truncated)?;
    if cnt > body.len() {
      return Err(Error::Protocol);
    }
    let mut entry_li = Vec::with_capacity(cnt);
    for _ in 0..cnt {
      entry_li.push(CatalogEntry::decode(&mut reader)?);
    }
    if !reader.is_empty() {
      return Err(Error::Protocol);
    }
    Ok(Self::from_entry_li(entry_li))
  }

  /// Loads the checkpoint and replays its delta journal.
  pub fn load(root: &FsPath) -> Result<Self> {
    let raw = match fs::read(Self::catalog_path(root)) {
      Ok(raw) => raw,
      Err(err) if err.kind() == ErrorKind::NotFound => Vec::new(),
      Err(err) => return Err(err.into()),
    };
    let mut catalog = Self::from_bytes(&raw)?;
    catalog.replay(root)?;
    Ok(catalog)
  }

  /// Loads the checkpoint and replays its journal without rewriting anything.
  ///
  /// A read-only session (for example `--dry-run`) must leave `.msync/`
  /// byte-for-byte untouched: no compaction checkpoint, no journal truncation,
  /// no lock file creation.
  pub fn load_read_only(root: &FsPath) -> Result<Self> {
    let raw = match fs::read(Self::catalog_path(root)) {
      Ok(raw) => raw,
      Err(err) if err.kind() == ErrorKind::NotFound => Vec::new(),
      Err(err) => return Err(err.into()),
    };
    let mut catalog = Self::from_bytes(&raw)?;
    catalog.replay_inner(root, false)?;
    Ok(catalog)
  }

  /// Drops entries that no longer match the on-disk tree.
  ///
  /// A live entry survives only while its file still exists with the recorded
  /// size and mtime. A tombstone survives only while its path stays absent: a
  /// file resurrected out of band invalidates the deletion intent. Dropped
  /// paths are journaled as removals so the next save trims the checkpoint.
  /// Returns the number of dropped entries.
  pub fn retain_fresh(&mut self, root: &FsPath) -> usize {
    let entries = mem::take(&mut self.entries);
    let before_cnt = entries.len();
    let mut keep = Vec::with_capacity(before_cnt);
    let mut dropped_li = Vec::new();
    for item in entries {
      let fresh = match fs::symlink_metadata(root.join(item.lengthy.entry.path.as_rel())) {
        Ok(meta) => {
          !item.tombstone
            && !meta.file_type().is_symlink()
            && meta.is_file()
            && meta.len() == item.lengthy.entry.payload_len
            && metadata_mtime_ns(&meta) == item.lengthy.entry.timestamp.as_u64()
        }
        Err(err) if err.kind() == ErrorKind::NotFound => item.tombstone,
        Err(_) => false,
      };
      if fresh {
        keep.push(item);
      } else {
        dropped_li.push(item.lengthy.entry.path);
      }
    }
    let dropped_cnt = before_cnt - keep.len();
    if dropped_cnt == 0 {
      self.entries = keep;
      return 0;
    }
    let mut pending = self.pending.take();
    for path in dropped_li {
      pending.insert(path, false);
    }
    *self = Self::from_entry_li(keep);
    *self.pending.borrow_mut() = pending;
    dropped_cnt
  }

  /// Folds a fresh local scan into this catalog, reusing matching persisted
  /// entries instead of rebuilding the table.
  ///
  /// Entries the scan no longer reports (deleted, changed, or filtered) are
  /// dropped, and scan entries are added or replaced. When the scan matches the
  /// checkpoint exactly nothing is reindexed or journaled, which is the warm
  /// no-change path.
  pub fn merge_scan(&mut self, scan_li: Vec<CatalogEntry>) -> ScanMerge {
    let mut fresh: HashMap<Path, CatalogEntry> = HashMap::with_capacity(scan_li.len());
    for item in scan_li {
      fresh.insert(item.lengthy.entry.path.clone(), item);
    }
    let entries = mem::take(&mut self.entries);
    let mut keep = Vec::with_capacity(entries.len());
    let mut dropped_li = Vec::new();
    for item in entries {
      let path = &item.lengthy.entry.path;
      if fresh.get(path).is_some_and(|scan| *scan == item) {
        fresh.remove(path);
        keep.push(item);
      } else {
        dropped_li.push(item.lengthy.entry.path);
      }
    }
    let merge = ScanMerge {
      reused_cnt: keep.len(),
      added_cnt: fresh.len(),
      dropped_cnt: dropped_li.len(),
    };
    if merge.added_cnt == 0 && merge.dropped_cnt == 0 {
      self.entries = keep;
      return merge;
    }
    let added_li: Vec<Path> = fresh.keys().cloned().collect();
    keep.extend(fresh.into_values());
    let mut pending = self.pending.take();
    for path in dropped_li {
      pending.insert(path, false);
    }
    for path in added_li {
      pending.insert(path, true);
    }
    *self = Self::from_entry_li(keep);
    *self.pending.borrow_mut() = pending;
    merge
  }

  /// Replays durable deltas, then folds the prefix into a fresh checkpoint so a
  /// later append cannot land behind a torn frame.
  pub fn replay(&mut self, root: &FsPath) -> Result<()> {
    self.replay_inner(root, true)
  }

  fn replay_inner(&mut self, root: &FsPath, write_back: bool) -> Result<()> {
    let wal = Wal::new(Self::journal_path(root));
    let replay = wal.replay()?;
    let mut clean = !replay.torn;
    for body in &replay.record_li {
      if !self.apply_record(body) {
        clean = false;
        break;
      }
    }
    if write_back && (!clean || !replay.record_li.is_empty()) {
      self.checkpoint(root)?;
    }
    Ok(())
  }

  /// Journals pending changes with one `fsync`; compacts when the log grows.
  pub fn save(&self, root: &FsPath) -> Result<()> {
    let pending = self.pending.borrow();
    if pending.is_empty() {
      return Ok(());
    }
    let body_li: Vec<Vec<u8>> = pending
      .iter()
      .filter_map(|(path, upsert)| {
        if *upsert {
          self.get(path).map(encode_upsert_record)
        } else {
          Some(encode_remove_record(path))
        }
      })
      .collect();
    drop(pending);
    let mut wal = Wal::new(Self::journal_path(root));
    wal.append_batch(body_li.iter().map(Vec::as_slice))?;
    self.pending.borrow_mut().clear();
    if wal.file_len() > CATALOG_COMPACT_BYTES {
      self.checkpoint(root)?;
    }
    Ok(())
  }

  /// Atomically rewrites the checkpoint and truncates the delta journal.
  pub fn checkpoint(&self, root: &FsPath) -> Result<()> {
    write_atomic(&Self::catalog_path(root), &self.to_bytes())?;
    truncate_file(&Self::journal_path(root))?;
    self.pending.borrow_mut().clear();
    Ok(())
  }

  fn apply_record(&mut self, body: &[u8]) -> bool {
    let mut reader = Reader::new(body);
    let Ok(op) = reader.u8() else {
      return false;
    };
    // Replayed records are already durable; keep the caller's pending set.
    let saved = self.pending.replace(HashMap::new());
    let ok = match op {
      CATALOG_OP_UPSERT => match CatalogEntry::decode(&mut reader) {
        Ok(item) if reader.is_empty() => {
          self.put(item);
          true
        }
        _ => false,
      },
      CATALOG_OP_REMOVE => match Path::decode(&mut reader) {
        Ok(path) if reader.is_empty() => {
          self.remove(&path);
          true
        }
        _ => false,
      },
      _ => false,
    };
    *self.pending.borrow_mut() = saved;
    ok
  }
}
