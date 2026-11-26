use std::{collections::BTreeMap, num::NonZeroU8, rc::Rc};

use crate::{
  chunk::{ChunkMeta, empty_chunk_li},
  model::{
    AreaSlice, Entry, EntryFingerprint, KeyDeriver, LengthyEntry, Path, PayloadDigest,
    ReconciliationIndex, ReconciliationRange, SubspaceId, Summary,
  },
  proto::SyncEntryMeta,
};

const DOMAIN_TREE_ROOT: &str = "mpath/sync-tree-root/v1";

/// One catalog item combining entry coordinates, tombstone flag, FastCDC chunks,
/// and a precomputed content fingerprint reused by every RBSR summary pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CatalogEntry {
  pub lengthy: LengthyEntry,
  pub tombstone: bool,
  pub chunk_li: Rc<[ChunkMeta]>,
  pub fingerprint: EntryFingerprint,
}

impl CatalogEntry {
  /// Builds a live catalog entry.
  #[must_use]
  pub fn live(entry: Entry, available: u64, chunk_li: impl Into<Rc<[ChunkMeta]>>) -> Self {
    let fingerprint = EntryFingerprint::of_catalog(&entry, false);
    Self {
      lengthy: LengthyEntry::new(entry, available),
      tombstone: false,
      chunk_li: chunk_li.into(),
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
      chunk_li: empty_chunk_li(),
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

  /// Converts into the wire metadata representation.
  #[must_use]
  pub fn to_sync_meta(&self) -> SyncEntryMeta {
    SyncEntryMeta {
      lengthy: self.lengthy.clone(),
      tombstone: self.tombstone,
      chunk_li: Rc::clone(&self.chunk_li),
    }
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
      chunk_li: meta.chunk_li,
      fingerprint,
    }
  }
}

/// Metadata-first catalog indexed by canonical path, plus a reconciliation-order
/// index so RBSR range queries stay `O(log N + K)` instead of scanning the tree.
#[derive(Clone, Debug, Default)]
pub struct SyncCatalog {
  by_path: BTreeMap<Path, CatalogEntry>,
  by_order: BTreeMap<ReconciliationIndex, Path>,
}

impl SyncCatalog {
  /// Creates an empty catalog.
  #[must_use]
  pub fn new() -> Self {
    Self {
      by_path: BTreeMap::new(),
      by_order: BTreeMap::new(),
    }
  }

  /// Number of tracked paths (including tombstones).
  #[must_use]
  pub fn len(&self) -> usize {
    self.by_path.len()
  }

  /// True when the catalog has no entries.
  #[must_use]
  pub fn is_empty(&self) -> bool {
    self.by_path.is_empty()
  }

  /// Number of live (non-tombstone) files.
  #[must_use]
  pub fn live_cnt(&self) -> usize {
    self.by_path.values().filter(|e| !e.tombstone).count()
  }

  /// Looks up an entry by path.
  #[must_use]
  pub fn get(&self, path: &Path) -> Option<&CatalogEntry> {
    self.by_path.get(path)
  }

  /// Iterates over all entries in canonical path order.
  pub fn iter(&self) -> impl Iterator<Item = (&Path, &CatalogEntry)> {
    self.by_path.iter()
  }

  /// Iterates over entries inside `slice` via the reconciliation-order index.
  pub fn iter_slice<'a>(&'a self, slice: &'a AreaSlice) -> impl Iterator<Item = &'a CatalogEntry> {
    let iter = match &slice.range.end {
      Some(end) if slice.range.start >= *end => self
        .by_order
        .range(slice.range.start.clone()..slice.range.start.clone()),
      Some(end) => self.by_order.range(slice.range.start.clone()..end.clone()),
      None => self.by_order.range(slice.range.start.clone()..),
    };
    iter
      .filter_map(move |(_, path)| self.by_path.get(path))
      .filter(move |item| slice.includes_entry(&item.lengthy.entry))
  }

  /// Iterates over entries under `prefix` via a lexicographic path range.
  pub fn iter_prefix<'a>(&'a self, prefix: &'a Path) -> impl Iterator<Item = &'a CatalogEntry> {
    self
      .by_path
      .range(prefix.clone()..)
      .map(|(_, item)| item)
      .take_while(move |item| prefix.is_prefix_of(&item.lengthy.entry.path))
  }

  /// Inserts or replaces an entry, keeping both indexes consistent.
  pub fn put(&mut self, item: CatalogEntry) {
    let path = item.lengthy.entry.path.clone();
    let order = ReconciliationIndex::of_entry(&item.lengthy.entry);
    if let Some(prev) = self.by_path.insert(path.clone(), item) {
      self
        .by_order
        .remove(&ReconciliationIndex::of_entry(&prev.lengthy.entry));
    }
    self.by_order.insert(order, path);
  }

  /// Removes an entry completely (normal deletions use tombstones).
  pub fn remove(&mut self, path: &Path) -> Option<CatalogEntry> {
    let removed = self.by_path.remove(path)?;
    self
      .by_order
      .remove(&ReconciliationIndex::of_entry(&removed.lengthy.entry));
    Some(removed)
  }

  /// Marks `available` bytes for an existing path (e.g. after download completes).
  pub fn set_available(&mut self, path: &Path, available: u64) -> bool {
    let Some(item) = self.by_path.get_mut(path) else {
      return false;
    };
    item.lengthy.set_available(available);
    true
  }

  /// Dehydrates local payload (`available -> 0`) without creating a tombstone.
  pub fn forget_payload(&mut self, path: &Path) -> bool {
    let Some(item) = self.by_path.get_mut(path) else {
      return false;
    };
    item.lengthy.dehydrate();
    true
  }

  /// Lists lengthy entries matching `prefix` (or all entries if `None`).
  #[must_use]
  pub fn entry_li(&self, prefix: Option<&Path>) -> Vec<LengthyEntry> {
    self
      .by_path
      .values()
      .filter(|item| {
        !item.tombstone && prefix.is_none_or(|p| p.is_prefix_of(&item.lengthy.entry.path))
      })
      .map(|item| item.lengthy.clone())
      .collect()
  }

  /// Computes the RBSR summary over `slice`.
  #[must_use]
  pub fn summarise_slice(&self, slice: &AreaSlice) -> Summary {
    let mut sum = Summary::neutral();
    for item in self.iter_slice(slice) {
      sum.combine_in_place(&item.summary());
    }
    sum
  }

  /// Splits `slice` into at most `k` disjoint subslices with summaries.
  #[must_use]
  pub fn split_slice(&self, slice: &AreaSlice, k: NonZeroU8) -> Vec<(AreaSlice, Summary)> {
    // `iter_slice` already yields reconciliation order from `by_order`.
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

  /// Returns all catalog entries falling inside `slice`.
  #[must_use]
  pub fn slice_entry_li(&self, slice: &AreaSlice) -> Vec<CatalogEntry> {
    self.iter_slice(slice).cloned().collect()
  }

  /// Returns all entries matching `prefix`.
  #[must_use]
  pub fn prefix_entry_li(&self, prefix: &Path) -> Vec<CatalogEntry> {
    self.iter_prefix(prefix).cloned().collect()
  }

  /// Computes a deterministic BLAKE3 tree root over all live entries under `prefix`.
  #[must_use]
  pub fn directory_root_digest(&self, prefix: &Path) -> PayloadDigest {
    let mut deriver = KeyDeriver::new(DOMAIN_TREE_ROOT);
    for (path, item) in &self.by_path {
      if item.tombstone || !prefix.is_prefix_of(path) {
        continue;
      }
      deriver.update(&(path.text_len() as u32).to_be_bytes());
      if path.is_empty() {
        deriver.update(b"/");
      } else {
        for comp in path.component_li() {
          deriver.update(b"/");
          deriver.update(comp.as_str().as_bytes());
        }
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
    for (path, item) in &self.by_path {
      if !item.tombstone && prefix.is_prefix_of(path) {
        file_cnt += 1;
        byte_cnt = byte_cnt.saturating_add(item.lengthy.entry.payload_len);
      }
    }
    (file_cnt, byte_cnt)
  }

  /// Checks whether any local entry matches `subspace` and `path`.
  #[must_use]
  pub fn contains_subspace(&self, subspace: SubspaceId, path: &Path) -> bool {
    self
      .by_path
      .get(path)
      .is_some_and(|item| item.lengthy.entry.subspace == subspace)
  }
}
