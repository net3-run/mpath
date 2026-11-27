mod treap;

use std::{collections::BTreeMap, num::NonZeroU8, rc::Rc};

use ihash::{HashMap, HashMapExt};
use treap::{OrderTreap, diff_sum};

use crate::{
  chunk::{CHUNK_AVG_MAX, ChunkMeta, adaptive_chunk_spec, empty_chunk_li},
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
  pub chunk_avg_len: u32,
  pub chunk_li: Rc<[ChunkMeta]>,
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
    let fingerprint = EntryFingerprint::of_catalog(&entry, false);
    Self {
      lengthy: LengthyEntry::new(entry, available),
      tombstone: false,
      chunk_avg_len,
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
      chunk_avg_len: 0,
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
      fingerprint,
    }
  }
}

/// Metadata-first catalog indexed by canonical path plus an augmented order-statistic
/// treap in reconciliation order so RBSR summaries and splits stay `O(log N)`.
#[derive(Clone, Debug, Default)]
pub struct SyncCatalog {
  by_path: BTreeMap<Path, CatalogEntry>,
  by_order: OrderTreap,
  subspace_cnt: HashMap<SubspaceId, usize>,
}

impl SyncCatalog {
  /// Creates an empty catalog.
  #[must_use]
  pub fn new() -> Self {
    Self {
      by_path: BTreeMap::new(),
      by_order: OrderTreap::new(),
      subspace_cnt: HashMap::new(),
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

  /// Iterates over entries inside `slice` via the reconciliation-order treap.
  pub fn iter_slice<'a>(&'a self, slice: &'a AreaSlice) -> impl Iterator<Item = &'a CatalogEntry> {
    self
      .by_order
      .iter_range(&slice.range.start, slice.range.end.as_ref())
      .filter_map(move |key| self.by_path.get(&key.path))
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

  /// Inserts or replaces an entry, keeping path, treap, and subspace indexes consistent.
  pub fn put(&mut self, item: CatalogEntry) {
    let path = item.lengthy.entry.path.clone();
    let order = ReconciliationIndex::of_entry(&item.lengthy.entry);
    let sum = item.summary();
    let new_sub = item.lengthy.entry.subspace;
    if let Some(prev) = self.by_path.insert(path, item) {
      self.dec_subspace(prev.lengthy.entry.subspace);
      self
        .by_order
        .remove(&ReconciliationIndex::of_entry(&prev.lengthy.entry));
    }
    self.inc_subspace(new_sub);
    self.by_order.insert(order, sum);
  }

  /// Removes an entry completely (normal deletions use tombstones).
  pub fn remove(&mut self, path: &Path) -> Option<CatalogEntry> {
    let removed = self.by_path.remove(path)?;
    self.dec_subspace(removed.lengthy.entry.subspace);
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
    if slice.path_prefix.is_empty() || self.by_path.is_empty() {
      return true;
    }
    let first_ok = self
      .by_path
      .first_key_value()
      .is_some_and(|(p, _)| slice.path_prefix.is_prefix_of(p));
    let last_ok = self
      .by_path
      .last_key_value()
      .is_some_and(|(p, _)| slice.path_prefix.is_prefix_of(p));
    first_ok && last_ok
  }

  /// Computes the RBSR summary over `slice` in `O(log N)` when `slice` covers
  /// every indexed subspace/prefix, falling back to filtered range scan otherwise.
  #[must_use]
  pub fn summarise_slice(&self, slice: &AreaSlice) -> Summary {
    if self.covers_all_entries(slice) {
      return self
        .by_order
        .range_summary(&slice.range.start, slice.range.end.as_ref());
    }
    let mut sum = Summary::neutral();
    for item in self.iter_slice(slice) {
      sum.combine_in_place(&item.summary());
    }
    sum
  }

  /// Splits `slice` into at most `k` disjoint subslices with summaries in
  /// `O(k log N)` on uniform subspace/prefix trees.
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
    let lo_sum = self.by_order.summary_less_than(&slice.range.start);
    let lo_rank = lo_sum.count;
    let hi_sum = match &slice.range.end {
      Some(end) if *end <= slice.range.start => lo_sum.clone(),
      Some(end) => self.by_order.summary_less_than(end),
      None => self.by_order.total_summary(),
    };
    let n = hi_sum.count.saturating_sub(lo_rank);
    if n <= 1 {
      return vec![(slice.clone(), diff_sum(&hi_sum, &lo_sum))];
    }
    let parts = u64::from(k.get()).min(n).max(2);
    let mut out = Vec::with_capacity(parts as usize);
    let mut cur_start = Some(slice.range.start.clone());
    let mut prev_sum = lo_sum;
    for i in 0..parts {
      let hi_off = ((i + 1) * n) / parts;
      let is_last = i + 1 == parts;
      let (end, next_sum) = if is_last {
        (slice.range.end.clone(), hi_sum.clone())
      } else {
        let Some(bound) = self.by_order.kth_key(lo_rank + hi_off) else {
          return vec![(slice.clone(), self.summarise_slice(slice))];
        };
        let bsum = self.by_order.summary_less_than(bound);
        (Some(bound.clone()), bsum)
      };
      let start = cur_start
        .take()
        .unwrap_or_else(|| slice.range.start.clone());
      cur_start = end.clone();
      let sub = AreaSlice {
        subspace: slice.subspace,
        path_prefix: slice.path_prefix.clone(),
        range: ReconciliationRange { start, end },
      };
      out.push((sub, diff_sum(&next_sum, &prev_sum)));
      prev_sum = next_sum;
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
