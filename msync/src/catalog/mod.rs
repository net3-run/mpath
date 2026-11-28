//! Compact flat sync catalog.
//!
//! Entries live in one contiguous `Vec` sorted by reconciliation order
//! `(timestamp, path, subspace)`, with a parallel prefix-sum array so RBSR
//! `summarise_slice` and `split_slice` are `O(log N)` / `O(k)` instead of
//! walking a pointer tree. Path lookups use a single hash index; path-order
//! operations (directory digests) sort a borrowed index on demand, which keeps
//! the steady-state footprint to three flat allocations.

use std::{
  cell::RefCell,
  cmp::Ordering,
  fs,
  io::ErrorKind,
  mem,
  num::NonZeroU8,
  path::{Path as FsPath, PathBuf},
  rc::Rc,
};

use ihash::{HashMap, HashMapExt};
use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, varint,
};

use crate::{
  Error, Result,
  cache_store::{Wal, truncate_file, write_atomic},
  chunk::{CHUNK_AVG_MAX, ChunkMeta, adaptive_chunk_spec, chunk_offset_li, empty_chunk_li},
  ignore::{STATE_DIR, metadata_mtime_ns},
  model::{
    AreaSlice, Entry, EntryFingerprint, KeyDeriver, LengthyEntry, Path, PayloadDigest,
    ReconciliationIndex, ReconciliationRange, SubspaceId, Summary, decode_vec, encode_vec,
  },
  proto::SyncEntryMeta,
  state::{STATE_TAIL_LEN, open_state, seal_state},
};

const DOMAIN_TREE_ROOT: &str = "mpath/sync-tree-root/v1";
const CATALOG_MAGIC: [u8; 4] = *b"MPSK";
const CATALOG_VERSION: u8 = 1;
const CATALOG_FILE_NAME: &str = "catalog.bin";
/// Delta journal beside the checkpoint; same framing as the chunk cache.
const CATALOG_LOG_NAME: &str = "catalog.log";
/// Journal size that folds into an atomic checkpoint.
const CATALOG_COMPACT_BYTES: u64 = 4 * 1024 * 1024;
const CATALOG_OP_UPSERT: u8 = 1;
const CATALOG_OP_REMOVE: u8 = 2;

/// One catalog item combining entry coordinates, tombstone flag, FastCDC chunks,
/// and a precomputed content fingerprint reused by every RBSR summary pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogEntry {
  pub lengthy: LengthyEntry,
  pub tombstone: bool,
  pub chunk_avg_len: u32,
  pub chunk_li: Rc<[ChunkMeta]>,
  /// `chunk_off_li[i]` is the byte start of chunk `i` (cached prefix sums).
  pub chunk_off_li: Rc<[u64]>,
  pub fingerprint: EntryFingerprint,
}

impl CatalogEntry {
  /// Builds a live catalog entry, deriving `chunk_avg_len` from `payload_len`
  /// whenever `chunk_li` is non-empty.
  #[must_use]
  pub fn live(entry: Entry, available: u64, chunk_li: impl Into<Rc<[ChunkMeta]>>) -> Self {
    let chunk_li: Rc<[ChunkMeta]> = chunk_li.into();
    let chunk_avg_len = if chunk_li.is_empty() {
      0
    } else {
      u32::try_from(adaptive_chunk_spec(entry.payload_len).1).unwrap_or(CHUNK_AVG_MAX as u32)
    };
    Self::live_with_avg(entry, available, chunk_avg_len, chunk_li)
  }

  /// Builds a live catalog entry with an explicit target FastCDC average chunk length.
  #[must_use]
  pub fn live_with_avg(
    entry: Entry,
    available: u64,
    chunk_avg_len: u32,
    chunk_li: impl Into<Rc<[ChunkMeta]>>,
  ) -> Self {
    let chunk_li: Rc<[ChunkMeta]> = chunk_li.into();
    let fingerprint = EntryFingerprint::of_catalog(&entry, false);
    Self {
      lengthy: LengthyEntry::new(entry, available),
      tombstone: false,
      chunk_avg_len,
      chunk_off_li: chunk_offset_li(&chunk_li).into(),
      chunk_li,
      fingerprint,
    }
  }

  /// Builds a tombstone catalog entry.
  #[must_use]
  pub fn tombstone_entry(entry: Entry) -> Self {
    let fingerprint = EntryFingerprint::of_catalog(&entry, true);
    Self {
      lengthy: LengthyEntry::new(entry, 0),
      tombstone: true,
      chunk_avg_len: 0,
      chunk_li: empty_chunk_li(),
      chunk_off_li: Rc::from([]),
      fingerprint,
    }
  }

  /// One-entry RBSR summary using the cached fingerprint.
  #[must_use]
  #[inline]
  pub const fn summary(&self) -> Summary {
    Summary {
      count: 1,
      size: self.lengthy.entry.payload_len,
      fingerprint: self.fingerprint,
    }
  }

  /// Converts into the compact wire metadata representation stamped with `file_id`.
  #[must_use]
  pub fn to_sync_meta(&self, file_id: u32) -> SyncEntryMeta {
    SyncEntryMeta {
      file_id,
      chunk_avg_len: self.chunk_avg_len,
      lengthy: self.lengthy.clone(),
      tombstone: self.tombstone,
    }
  }

  /// Replaces the chunk list and refreshes the cached offsets in one step so
  /// `chunk_li` and `chunk_off_li` cannot drift apart.
  pub fn set_chunk_li(&mut self, chunk_li: Rc<[ChunkMeta]>) {
    self.chunk_off_li = chunk_offset_li(&chunk_li).into();
    self.chunk_li = chunk_li;
  }

  /// Reconstructs from wire metadata (clamping local availability to `0` until fetched).
  #[must_use]
  pub fn from_remote_meta(meta: SyncEntryMeta) -> Self {
    let mut lengthy = meta.lengthy;
    lengthy.dehydrate();
    let fingerprint = EntryFingerprint::of_catalog(&lengthy.entry, meta.tombstone);
    Self {
      lengthy,
      tombstone: meta.tombstone,
      chunk_avg_len: meta.chunk_avg_len,
      chunk_li: empty_chunk_li(),
      chunk_off_li: Rc::from([]),
      fingerprint,
    }
  }

  #[inline]
  fn order(&self) -> ReconciliationIndex {
    ReconciliationIndex::of_entry(&self.lengthy.entry)
  }
}

#[inline]
fn diff_sum(hi: &Summary, lo: &Summary) -> Summary {
  Summary {
    count: hi.count.saturating_sub(lo.count),
    size: hi.size.saturating_sub(lo.size),
    fingerprint: hi.fingerprint.xor(lo.fingerprint),
  }
}

#[inline]
fn cmp_order(left: &CatalogEntry, right: &CatalogEntry) -> Ordering {
  left
    .lengthy
    .entry
    .timestamp
    .cmp(&right.lengthy.entry.timestamp)
    .then_with(|| left.lengthy.entry.path.cmp(&right.lengthy.entry.path))
    .then_with(|| {
      left
        .lengthy
        .entry
        .subspace
        .cmp(&right.lengthy.entry.subspace)
    })
}

/// Outcome of folding a fresh local scan into a warm-loaded catalog.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanMerge {
  /// Entries identical to the persisted checkpoint, kept without reindexing.
  pub reused_cnt: usize,
  /// New or changed entries taken from the scan.
  pub added_cnt: usize,
  /// Entries present in the checkpoint but absent (or stale) on disk.
  pub dropped_cnt: usize,
}

/// Flat metadata-first catalog sorted by reconciliation order with prefix sums.
#[derive(Clone, Debug)]
pub struct SyncCatalog {
  entries: Vec<CatalogEntry>,
  /// `prefix[i]` is the folded summary of `entries[..i]` (`len + 1` values).
  prefix: Vec<Summary>,
  by_path: HashMap<Path, u32>,
  subspace_cnt: HashMap<SubspaceId, usize>,
  min_path: Option<Path>,
  max_path: Option<Path>,
  /// `true` upserts, `false` removes, journaled on the next save.
  pending: RefCell<HashMap<Path, bool>>,
}

impl Default for SyncCatalog {
  fn default() -> Self {
    Self {
      entries: Vec::new(),
      prefix: vec![Summary::neutral()],
      by_path: HashMap::new(),
      subspace_cnt: HashMap::new(),
      min_path: None,
      max_path: None,
      pending: RefCell::new(HashMap::new()),
    }
  }
}

impl SyncCatalog {
  /// Creates an empty catalog.
  #[must_use]
  pub fn new() -> Self {
    Self::default()
  }

  /// Builds a catalog from an unordered entry list in one sort plus one prefix pass.
  #[must_use]
  pub fn from_entry_li(mut entry_li: Vec<CatalogEntry>) -> Self {
    // Later duplicates win, matching repeated `put` semantics.
    let mut latest: HashMap<Path, u32> = HashMap::with_capacity(entry_li.len());
    for (idx, item) in entry_li.iter().enumerate() {
      latest.insert(item.lengthy.entry.path.clone(), idx as u32);
    }
    if latest.len() != entry_li.len() {
      let mut unique = Vec::with_capacity(latest.len());
      for (idx, item) in entry_li.into_iter().enumerate() {
        let keep = latest
          .get(&item.lengthy.entry.path)
          .is_some_and(|&last| last == idx as u32);
        if keep {
          unique.push(item);
        }
      }
      entry_li = unique;
    }
    entry_li.sort_unstable_by(cmp_order);
    let mut by_path = HashMap::with_capacity(entry_li.len());
    for (idx, item) in entry_li.iter().enumerate() {
      by_path.insert(item.lengthy.entry.path.clone(), idx as u32);
    }
    let mut this = Self {
      prefix: Vec::with_capacity(entry_li.len() + 1),
      entries: entry_li,
      by_path,
      subspace_cnt: HashMap::new(),
      min_path: None,
      max_path: None,
      pending: RefCell::new(HashMap::new()),
    };
    this.prefix.push(Summary::neutral());
    for idx in 0..this.entries.len() {
      let summary = this.entries[idx].summary();
      let subspace = this.entries[idx].lengthy.entry.subspace;
      let path = this.entries[idx].lengthy.entry.path.clone();
      let mut next = this.prefix.last().copied().unwrap_or_else(Summary::neutral);
      next.combine_in_place(&summary);
      this.prefix.push(next);
      *this.subspace_cnt.entry(subspace).or_insert(0) += 1;
      this.track_path(&path);
    }
    this
  }

  /// Number of tracked paths (including tombstones).
  #[must_use]
  pub fn len(&self) -> usize {
    self.entries.len()
  }

  /// True when the catalog has no entries.
  #[must_use]
  pub fn is_empty(&self) -> bool {
    self.entries.is_empty()
  }

  /// Looks up an entry by path.
  #[must_use]
  pub fn get(&self, path: &Path) -> Option<&CatalogEntry> {
    let &idx = self.by_path.get(path)?;
    self.entries.get(idx as usize)
  }

  /// Iterates over all entries in reconciliation order.
  pub fn iter(&self) -> impl Iterator<Item = (&Path, &CatalogEntry)> {
    self
      .entries
      .iter()
      .map(|item| (&item.lengthy.entry.path, item))
  }

  /// Iterates over entries inside `slice` via binary-searched reconciliation bounds.
  pub fn iter_slice<'a>(&'a self, slice: &'a AreaSlice) -> impl Iterator<Item = &'a CatalogEntry> {
    let (lo, hi) = self.range_bounds(slice);
    let body = if hi > lo { &self.entries[lo..hi] } else { &[] };
    body
      .iter()
      .filter(move |item| slice.includes_entry(&item.lengthy.entry))
  }

  /// Iterates over entries under `prefix` (path order is not required by callers).
  pub fn iter_prefix<'a>(&'a self, prefix: &'a Path) -> impl Iterator<Item = &'a CatalogEntry> {
    self
      .entries
      .iter()
      .filter(move |item| prefix.is_prefix_of(&item.lengthy.entry.path))
  }

  fn track_path(&mut self, path: &Path) {
    if self.min_path.as_ref().is_none_or(|min| path < min) {
      self.min_path = Some(path.clone());
    }
    if self.max_path.as_ref().is_none_or(|max| max < path) {
      self.max_path = Some(path.clone());
    }
  }

  fn rebuild_path_map(&mut self) {
    self.by_path.clear();
    self.by_path.reserve(self.entries.len());
    for (idx, item) in self.entries.iter().enumerate() {
      self
        .by_path
        .insert(item.lengthy.entry.path.clone(), idx as u32);
    }
  }

  /// Recomputes prefix sums from `from` and keeps the trailing sentinel size.
  fn reindex_from(&mut self, from: usize) {
    self
      .prefix
      .resize(self.entries.len() + 1, Summary::neutral());
    for idx in from..self.entries.len() {
      let mut next = self.prefix[idx];
      next.combine_in_place(&self.entries[idx].summary());
      self.prefix[idx + 1] = next;
    }
  }

  fn recompute_bounds(&mut self) {
    self.min_path = None;
    self.max_path = None;
    for idx in 0..self.entries.len() {
      let path = self.entries[idx].lengthy.entry.path.clone();
      self.track_path(&path);
    }
  }

  /// Inserts or replaces an entry, keeping order, prefix sums, and indexes consistent.
  pub fn put(&mut self, item: CatalogEntry) {
    let path = item.lengthy.entry.path.clone();
    self.pending.borrow_mut().insert(path.clone(), true);
    let old_sub = self
      .by_path
      .get(&path)
      .and_then(|&idx| self.entries.get(idx as usize))
      .map(|prev| prev.lengthy.entry.subspace);
    let new_sub = item.lengthy.entry.subspace;
    if let Some(&idx) = self.by_path.get(&path)
      && let Some(prev) = self.entries.get(idx as usize)
    {
      if prev.order() == item.order() {
        self.entries[idx as usize] = item;
        self.reindex_from(idx as usize);
        self.inc_subspace(new_sub);
        if let Some(old) = old_sub {
          self.dec_subspace(old);
        }
        return;
      }
      // Reconciliation key changed (timestamp/subspace): move within the table.
      let idx = idx as usize;
      self.entries.remove(idx);
      self.prefix.remove(idx + 1);
      // Keep the running totals valid before appending at the end.
      self.reindex_from(idx);
      self.by_path.remove(&path);
      self.insert_at(item);
      // Removing `idx` shifts every later entry, so rebuild the whole map.
      self.rebuild_path_map();
      self.inc_subspace(new_sub);
      if let Some(old) = old_sub {
        self.dec_subspace(old);
      }
      return;
    }
    let pos = self.insert_at(item);
    if pos == self.entries.len() - 1 {
      self.by_path.insert(path.clone(), pos as u32);
    } else {
      self.rebuild_path_map();
    }
    self.inc_subspace(new_sub);
    self.track_path(&path);
  }

  /// Inserts or replaces a batch. Large batches rebuild the sorted table in
  /// `O((N + K) log(N + K))` instead of paying `O(N)` per insertion.
  pub fn put_li(&mut self, item_li: impl IntoIterator<Item = CatalogEntry>) {
    let item_li: Vec<CatalogEntry> = item_li.into_iter().collect();
    if item_li.len() < 32 {
      for item in item_li {
        self.put(item);
      }
      return;
    }
    let mut pending = self.pending.take();
    for item in &item_li {
      pending.insert(item.lengthy.entry.path.clone(), true);
    }
    let mut all = Vec::with_capacity(self.entries.len() + item_li.len());
    all.extend(self.entries.iter().cloned());
    all.extend(item_li);
    *self = Self::from_entry_li(all);
    *self.pending.borrow_mut() = pending;
  }

  /// Inserts `item` into its reconciliation slot and returns the slot.
  fn insert_at(&mut self, item: CatalogEntry) -> usize {
    let order = item.order();
    let pos = self.entries.partition_point(|entry| entry.order() < order);
    if pos == self.entries.len() {
      self.entries.push(item);
      let mut next = self.prefix.last().copied().unwrap_or_else(Summary::neutral);
      next.combine_in_place(&self.entries[pos].summary());
      self.prefix.push(next);
    } else {
      self.entries.insert(pos, item);
      self.prefix.insert(pos + 1, Summary::neutral());
      self.reindex_from(pos);
    }
    pos
  }

  fn inc_subspace(&mut self, sub: SubspaceId) {
    *self.subspace_cnt.entry(sub).or_insert(0) += 1;
  }

  fn dec_subspace(&mut self, sub: SubspaceId) {
    if let Some(cnt) = self.subspace_cnt.get_mut(&sub) {
      if *cnt <= 1 {
        self.subspace_cnt.remove(&sub);
      } else {
        *cnt -= 1;
      }
    }
  }

  /// Removes an entry completely (normal deletions use tombstones).
  pub fn remove(&mut self, path: &Path) -> Option<CatalogEntry> {
    let idx = self.by_path.remove(path)? as usize;
    self.pending.borrow_mut().insert(path.clone(), false);
    let removed = self.entries.remove(idx);
    self.prefix.remove(idx + 1);
    self.reindex_from(idx);
    self.rebuild_path_map();
    self.dec_subspace(removed.lengthy.entry.subspace);
    if self.min_path.as_ref().is_some_and(|min| min == path)
      || self.max_path.as_ref().is_some_and(|max| max == path)
    {
      self.recompute_bounds();
    }
    Some(removed)
  }

  /// Marks `available` bytes for an existing path (e.g. after download completes).
  pub fn set_available(&mut self, path: &Path, available: u64) -> bool {
    let Some(&idx) = self.by_path.get(path) else {
      return false;
    };
    let Some(item) = self.entries.get_mut(idx as usize) else {
      return false;
    };
    item.lengthy.set_available(available);
    true
  }

  /// Dehydrates local payload (`available -> 0`) without creating a tombstone.
  pub fn forget_payload(&mut self, path: &Path) -> bool {
    let Some(&idx) = self.by_path.get(path) else {
      return false;
    };
    let Some(item) = self.entries.get_mut(idx as usize) else {
      return false;
    };
    item.lengthy.dehydrate();
    true
  }

  /// Lists lengthy entries matching `prefix` (or all entries if `None`).
  #[must_use]
  pub fn entry_li(&self, prefix: Option<&Path>) -> Vec<LengthyEntry> {
    self
      .entries
      .iter()
      .filter(|item| {
        !item.tombstone && prefix.is_none_or(|p| p.is_prefix_of(&item.lengthy.entry.path))
      })
      .map(|item| item.lengthy.clone())
      .collect()
  }

  fn covers_all_entries(&self, slice: &AreaSlice) -> bool {
    let subspace_ok = match slice.subspace {
      None => true,
      Some(sub) => {
        self.subspace_cnt.is_empty()
          || (self.subspace_cnt.len() == 1 && self.subspace_cnt.contains_key(&sub))
      }
    };
    if !subspace_ok {
      return false;
    }
    if slice.path_prefix.is_empty() || self.entries.is_empty() {
      return true;
    }
    let within = |path: &Option<Path>| {
      path
        .as_ref()
        .is_some_and(|p| slice.path_prefix.is_prefix_of(p))
    };
    within(&self.min_path) && within(&self.max_path)
  }

  /// Binary-searches the reconciliation range bounds `[lo, hi)`.
  fn range_bounds(&self, slice: &AreaSlice) -> (usize, usize) {
    let start = &slice.range.start;
    let lo = self
      .entries
      .partition_point(|item| start.cmp_entry(&item.lengthy.entry) == Ordering::Less);
    let hi = match &slice.range.end {
      None => self.entries.len(),
      Some(end) => self
        .entries
        .partition_point(|item| end.cmp_entry(&item.lengthy.entry) == Ordering::Less),
    };
    (lo, hi.max(lo))
  }

  /// Computes the RBSR summary over `slice` in `O(log N)` when `slice` covers
  /// every indexed subspace/prefix, falling back to a filtered range scan otherwise.
  #[must_use]
  pub fn summarise_slice(&self, slice: &AreaSlice) -> Summary {
    let (lo, hi) = self.range_bounds(slice);
    if self.covers_all_entries(slice) {
      return diff_sum(&self.prefix[hi], &self.prefix[lo]);
    }
    let mut sum = Summary::neutral();
    for item in &self.entries[lo..hi] {
      if slice.includes_entry(&item.lengthy.entry) {
        sum.combine_in_place(&item.summary());
      }
    }
    sum
  }

  /// Splits `slice` into at most `k` disjoint subslices with summaries.
  #[must_use]
  pub fn split_slice(&self, slice: &AreaSlice, k: NonZeroU8) -> Vec<(AreaSlice, Summary)> {
    if self.covers_all_entries(slice) {
      return self.split_slice_fast(slice, k);
    }
    let matching: Vec<&CatalogEntry> = self.iter_slice(slice).collect();
    let n = matching.len();
    if n <= 1 {
      return vec![(slice.clone(), self.summarise_slice(slice))];
    }
    let parts = usize::from(k.get()).min(n).max(2);
    let mut out = Vec::with_capacity(parts);
    for i in 0..parts {
      let lo = (i * n) / parts;
      let hi = ((i + 1) * n) / parts;
      let start = if i == 0 {
        slice.range.start.clone()
      } else {
        ReconciliationIndex::of_entry(&matching[lo].lengthy.entry)
      };
      let end = if i + 1 == parts {
        slice.range.end.clone()
      } else {
        Some(ReconciliationIndex::of_entry(&matching[hi].lengthy.entry))
      };
      let sub = AreaSlice {
        subspace: slice.subspace,
        path_prefix: slice.path_prefix.clone(),
        range: ReconciliationRange { start, end },
      };
      let mut sum = Summary::neutral();
      for item in &matching[lo..hi] {
        sum.combine_in_place(&item.summary());
      }
      out.push((sub, sum));
    }
    out
  }

  fn split_slice_fast(&self, slice: &AreaSlice, k: NonZeroU8) -> Vec<(AreaSlice, Summary)> {
    let (lo, hi) = self.range_bounds(slice);
    let n = hi.saturating_sub(lo);
    if n <= 1 {
      return vec![(slice.clone(), diff_sum(&self.prefix[hi], &self.prefix[lo]))];
    }
    let parts = usize::from(k.get()).min(n).max(2);
    let mut out = Vec::with_capacity(parts);
    for i in 0..parts {
      let p_lo = lo + (i * n) / parts;
      let p_hi = lo + ((i + 1) * n) / parts;
      let start = if i == 0 {
        slice.range.start.clone()
      } else {
        ReconciliationIndex::of_entry(&self.entries[p_lo].lengthy.entry)
      };
      let end = if i + 1 == parts {
        slice.range.end.clone()
      } else {
        Some(ReconciliationIndex::of_entry(
          &self.entries[p_hi].lengthy.entry,
        ))
      };
      let sub = AreaSlice {
        subspace: slice.subspace,
        path_prefix: slice.path_prefix.clone(),
        range: ReconciliationRange { start, end },
      };
      out.push((sub, diff_sum(&self.prefix[p_hi], &self.prefix[p_lo])));
    }
    out
  }

  /// Returns all catalog entries falling inside `slice` in reconciliation order.
  #[must_use]
  pub fn slice_entry_li(&self, slice: &AreaSlice) -> Vec<CatalogEntry> {
    self.iter_slice(slice).cloned().collect()
  }

  /// Returns all entries matching `prefix`.
  #[must_use]
  pub fn prefix_entry_li(&self, prefix: &Path) -> Vec<CatalogEntry> {
    self.iter_prefix(prefix).cloned().collect()
  }

  /// Computes a deterministic BLAKE3 tree root over all live entries under
  /// `prefix`, independent of insertion order (path-sorted).
  #[must_use]
  pub fn directory_root_digest(&self, prefix: &Path) -> PayloadDigest {
    let mut matched: Vec<&CatalogEntry> = self
      .entries
      .iter()
      .filter(|item| !item.tombstone && prefix.is_prefix_of(&item.lengthy.entry.path))
      .collect();
    matched.sort_unstable_by(|left, right| left.lengthy.entry.path.cmp(&right.lengthy.entry.path));
    let mut deriver = KeyDeriver::new(DOMAIN_TREE_ROOT);
    for item in matched {
      let path = &item.lengthy.entry.path;
      deriver.update(&(path.text_len() as u32).to_be_bytes());
      deriver.update(b"/");
      if !path.is_empty() {
        deriver.update(path.as_rel().as_bytes());
      }
      deriver.update(&item.lengthy.entry.payload_len.to_be_bytes());
      deriver.update(item.lengthy.entry.payload_digest.as_bytes());
    }
    PayloadDigest::from(deriver.finalize())
  }

  /// Returns live entry count and total logical bytes under `prefix`.
  #[must_use]
  pub fn logical_total(&self, prefix: &Path) -> (u64, u64) {
    let mut file_cnt = 0u64;
    let mut byte_cnt = 0u64;
    for item in &self.entries {
      if !item.tombstone && prefix.is_prefix_of(&item.lengthy.entry.path) {
        file_cnt += 1;
        byte_cnt = byte_cnt.saturating_add(item.lengthy.entry.payload_len);
      }
    }
    (file_cnt, byte_cnt)
  }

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
      let fresh = match fs::metadata(root.join(item.lengthy.entry.path.as_rel())) {
        Ok(meta) => {
          !item.tombstone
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
    let wal = Wal::new(Self::journal_path(root));
    let replay = wal.replay()?;
    let mut clean = !replay.torn;
    for body in &replay.record_li {
      if !self.apply_record(body) {
        clean = false;
        break;
      }
    }
    if !clean || !replay.record_li.is_empty() {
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

impl Encode for CatalogEntry {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    self.lengthy.encode(w)?;
    w.u8(u8::from(self.tombstone))?;
    w.u32_be(self.chunk_avg_len)?;
    encode_vec(&self.chunk_li, w)
  }
}

impl<'de> Decode<'de> for CatalogEntry {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let lengthy = LengthyEntry::decode(r)?;
    let tombstone = r.u8()? != 0;
    let chunk_avg_len = r.u32_be()?;
    let chunk_li: Vec<ChunkMeta> = decode_vec(r)?;
    let chunk_off_li = chunk_offset_li(&chunk_li);
    Ok(Self {
      fingerprint: EntryFingerprint::of_catalog(&lengthy.entry, tombstone),
      lengthy,
      tombstone,
      chunk_avg_len,
      chunk_li: chunk_li.into(),
      chunk_off_li: chunk_off_li.into(),
    })
  }
}

fn catalog_entry_len(item: &CatalogEntry) -> usize {
  // Entry: subspace 32 + path (varint + text) + timestamp 8 + len 8 + digest 32,
  // then available 8, tombstone 1, avg 4, and the chunk-list count/records.
  let path = item.lengthy.entry.path.as_rel();
  32 + varint::encoded_len(path.len() as u64)
    + path.len()
    + 8
    + 8
    + 32
    + 8
    + 1
    + 4
    + varint::encoded_len(item.chunk_li.len() as u64)
    + item.chunk_li.len() * 20
}

fn encode_upsert_record(item: &CatalogEntry) -> Vec<u8> {
  let res = mpath_codec::encode_vec_uninit(1 + catalog_entry_len(item) + 16, |w| {
    w.u8(CATALOG_OP_UPSERT)?;
    item.encode(w)
  });
  res.unwrap_or_default()
}

fn encode_remove_record(path: &Path) -> Vec<u8> {
  let rel_len = path.as_rel().len();
  let res =
    mpath_codec::encode_vec_uninit(1 + varint::encoded_len(rel_len as u64) + rel_len, |w| {
      w.u8(CATALOG_OP_REMOVE)?;
      path.encode(w)
    });
  res.unwrap_or_default()
}
