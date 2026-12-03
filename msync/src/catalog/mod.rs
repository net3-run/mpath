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
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_vec,
  encode_vec, varint,
};

use crate::{
  Error, Result,
  cache_store::{Wal, truncate_file, write_atomic},
  chunk::{CHUNK_AVG_MAX, ChunkMeta, adaptive_chunk_spec, chunk_offset_li, empty_chunk_li},
  ignore::{STATE_DIR, metadata_mtime_ns},
  model::{
    AreaSlice, Entry, EntryFingerprint, KeyDeriver, LengthyEntry, Path, PayloadDigest,
    ReconciliationIndex, ReconciliationRange, SubspaceId, Summary,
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

mod codec;
mod index;
mod store;
