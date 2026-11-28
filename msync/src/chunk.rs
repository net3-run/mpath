use std::{
  cell::RefCell,
  fs::{self, File},
  io::{Error as IoError, ErrorKind, Read, Seek, SeekFrom},
  path::{Path as FsPath, PathBuf},
  rc::Rc,
};

use blake3::Hasher;
use ihash::{HashMap, HashMapExt, HashSet, hash128};
use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, varint,
};

use crate::{
  Error, Result,
  cache_store::{
    BlobStore, CHUNK_BLOB_DIR, DEFAULT_BLOB_LRU_CAP, GcStats, JOURNAL_COMPACT_BYTES,
    JOURNAL_FILE_NAME, Wal, blob_key, gc_dir, write_atomic, write_blob,
  },
  gear::{GEAR, GEAR_LS, select_masks},
  ignore::STATE_DIR,
  model::{PayloadDigest, decode_vec, encode_vec, payload_root},
  state::{
    STATE_TAIL_LEN, StateLock, mark_clean_shutdown as write_clean_marker, open_state, seal_state,
    take_clean_marker,
  },
};

/// Lower bound for adaptive average FastCDC chunk size (64 KiB).
pub const CHUNK_AVG_MIN: usize = 64 * 1024;
/// Upper bound for adaptive average FastCDC chunk size (4 MiB).
pub const CHUNK_AVG_MAX: usize = 4 * 1024 * 1024;
/// Hard ceiling for any single adaptive FastCDC chunk (8 MiB, under 16 MiB decode cap).
pub const CHUNK_HARD_MAX: usize = 8 * 1024 * 1024;
/// Small files at or below this threshold are consolidated into `PackBatch`.
pub const SMALL_FILE_MAX: usize = 32 * 1024;

/// Sliding scan window reused across large-file CDC passes (2 MiB).
const CDC_WINDOW: usize = 2 * 1024 * 1024;
const CACHE_MAGIC: [u8; 4] = *b"MPSC";
const CACHE_VERSION: u8 = 4;
const CACHE_FILE_NAME: &str = "chunk_cache.bin";
/// Wire size of one [`CacheMeta`]: mtime + size + avg + root digest + key + count.
const CACHE_META_WIRE_LEN: usize = 8 + 8 + 4 + 32 + 16 + 4;
const JOURNAL_OP_UPSERT: u8 = 1;
const JOURNAL_OP_REMOVE: u8 = 2;

/// Shard directory id for a content key (first two hex digits of `key`).
const fn shard_of_key(key: u128) -> u8 {
  ((key >> 124) as u8) * 16 + ((key >> 120) as u8 & 0xF)
}

/// Normalizes an average chunk size into valid power-of-two `(min, avg, max)` bounds.
#[must_use]
pub fn chunk_spec_from_avg(avg_len: usize) -> (usize, usize, usize) {
  let avg = avg_len
    .clamp(CHUNK_AVG_MIN, CHUNK_AVG_MAX)
    .next_power_of_two()
    .min(CHUNK_AVG_MAX);
  let min = avg / 4;
  let max = avg.saturating_mul(4).min(CHUNK_HARD_MAX);
  (min, avg, max)
}

/// Picks adaptive FastCDC `(min, avg, max)` parameters from `file_len`.
///
/// Uses `avg = clamp(next_pow2(sqrt(M) * 16), 64 KiB, 4 MiB)` so 40 GiB files
/// use 4 MiB average chunks (~10,240 chunks, ~200 KiB wire signature).
#[must_use]
pub fn adaptive_chunk_spec(file_len: u64) -> (usize, usize, usize) {
  let raw = ((file_len as f64).sqrt() * 16.0).ceil();
  let avg = if raw >= CHUNK_AVG_MAX as f64 {
    CHUNK_AVG_MAX
  } else {
    (raw as usize).max(CHUNK_AVG_MIN)
  };
  chunk_spec_from_avg(avg)
}

/// Single content-defined chunk length and fast 128-bit block digest (20 bytes on wire).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChunkMeta {
  pub len: u32,
  pub digest: [u8; 16],
}

impl Encode for ChunkMeta {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u32_be(self.len)?;
    w.buf(&self.digest)
  }
}

impl<'de> Decode<'de> for ChunkMeta {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      len: r.u32_be()?,
      digest: r.array()?,
    })
  }
}

/// Computes cumulative byte start offsets for each chunk in `chunk_li`.
#[must_use]
pub fn chunk_offset_li(chunk_li: &[ChunkMeta]) -> Vec<u64> {
  let mut out = Vec::with_capacity(chunk_li.len());
  let mut off = 0u64;
  for chunk in chunk_li {
    out.push(off);
    off = off.saturating_add(u64::from(chunk.len));
  }
  out
}

/// Returns a shared empty chunk slice without heap allocation.
#[must_use]
pub fn empty_chunk_li() -> Rc<[ChunkMeta]> {
  thread_local! {
    static EMPTY: Rc<[ChunkMeta]> = Rc::from([]);
  }
  EMPTY.with(Rc::clone)
}

pub(crate) fn rc_chunk_li(chunk_vec: Vec<ChunkMeta>) -> Rc<[ChunkMeta]> {
  if chunk_vec.is_empty() {
    empty_chunk_li()
  } else {
    Rc::from(chunk_vec)
  }
}

/// Cached FastCDC chunk index for one local file keyed by `(mtime_ns, size, chunk_avg_len)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChunkIndex {
  pub mtime_ns: u64,
  pub size: u64,
  pub chunk_avg_len: u32,
  pub root_digest: PayloadDigest,
  pub chunk_li: Rc<[ChunkMeta]>,
}

impl Encode for FileChunkIndex {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u64_be(self.mtime_ns)?;
    w.u64_be(self.size)?;
    w.u32_be(self.chunk_avg_len)?;
    self.root_digest.encode(w)?;
    encode_vec(&self.chunk_li, w)
  }
}

impl<'de> Decode<'de> for FileChunkIndex {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let mtime_ns = r.u64_be()?;
    let size = r.u64_be()?;
    let chunk_avg_len = r.u32_be()?;
    let root_digest = PayloadDigest::decode(r)?;
    let chunk_vec: Vec<ChunkMeta> = decode_vec(r)?;
    Ok(Self {
      mtime_ns,
      size,
      chunk_avg_len,
      root_digest,
      chunk_li: rc_chunk_li(chunk_vec),
    })
  }
}

/// Flat per-file cache metadata; chunk lists live in content-addressed blobs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CacheMeta {
  mtime_ns: u64,
  size: u64,
  chunk_avg_len: u32,
  root_digest: PayloadDigest,
  chunk_key: u128,
  chunk_cnt: u32,
}

impl Encode for CacheMeta {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u64_be(self.mtime_ns)?;
    w.u64_be(self.size)?;
    w.u32_be(self.chunk_avg_len)?;
    self.root_digest.encode(w)?;
    w.buf(&self.chunk_key.to_be_bytes())?;
    w.u32_be(self.chunk_cnt)
  }
}

impl<'de> Decode<'de> for CacheMeta {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      mtime_ns: r.u64_be()?,
      size: r.u64_be()?,
      chunk_avg_len: r.u32_be()?,
      root_digest: PayloadDigest::decode(r)?,
      chunk_key: u128::from_be_bytes(r.array()?),
      chunk_cnt: r.u32_be()?,
    })
  }
}

/// Journal, blob directory, and in-session chunk lists for one cache handle.
#[derive(Debug, Default)]
struct CacheIo {
  root: Option<PathBuf>,
  chunks_dir: Option<PathBuf>,
  wal: Option<Wal>,
  blobs: Option<BlobStore>,
  /// Exclusive writer lock, taken when durable state already exists or on the
  /// first save. Held until the cache handle drops.
  lock: Option<StateLock>,
  /// Shards holding chunk keys dereferenced since the last successful sweep.
  dirty_shard: HashSet<u8>,
  /// Chunk lists of entries written before a blob directory is attached (or
  /// when the blob write failed), so memory-only use stays correct.
  hot: HashMap<String, Rc<[ChunkMeta]>>,
}

impl CacheIo {
  fn append(&mut self, body: &[u8]) {
    if let Some(wal) = self.wal.as_mut()
      && let Err(err) = wal.append(body)
    {
      log::warn!("failed to append chunk cache journal record: {err}");
    }
  }

  fn wal_bytes(&self) -> u64 {
    self.wal.as_ref().map_or(0, Wal::bytes)
  }
}

/// Persistent FastCDC index cache stored under `<root>/.msync/`.
///
/// The index file only holds flat per-file metadata; chunk lists live in
/// `chunks/<shard>/<key>.cnk` and are hydrated on demand through a bounded
/// LRU. Every mutation appends a checksummed journal record with `fsync` so a
/// crash replays cleanly; [`Self::checkpoint`] compacts and truncates it.
#[derive(Debug)]
pub struct ChunkCache {
  entry_map: HashMap<String, CacheMeta>,
  /// Live reference count per content key, so GC never rescans the index.
  key_ref_cnt: HashMap<u128, u32>,
  io: RefCell<CacheIo>,
}

impl Default for ChunkCache {
  fn default() -> Self {
    Self {
      entry_map: HashMap::new(),
      key_ref_cnt: HashMap::new(),
      io: RefCell::new(CacheIo::default()),
    }
  }
}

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

  /// Like [`Self::open`] with an explicit chunk-list LRU bound.
  pub fn open_with_lru_cap(root: &FsPath, lru_cap: usize) -> Result<Self> {
    let index_path = Self::cache_path(root);
    // Durable state exists: take the single-writer lock before replaying or
    // self-healing so two processes cannot compact or truncate concurrently.
    // A fresh root stays untouched until the first save, keeping dry runs free
    // of `.msync/` side effects.
    let lock = if root.join(STATE_DIR).is_dir() {
      let lock = StateLock::new(root);
      lock.ensure()?;
      Some(lock)
    } else {
      None
    };
    let raw = match fs::read(&index_path) {
      Ok(raw) => raw,
      Err(err) if err.kind() == ErrorKind::NotFound => Vec::new(),
      Err(err) => return Err(err.into()),
    };
    let mut cache = Self::from_bytes(&raw)?;
    cache.attach(root, lru_cap);
    cache.io.borrow_mut().lock = lock;
    if let Some(replay) = {
      let io = cache.io.borrow();
      io.wal.as_ref().map(Wal::replay).transpose()?
    } {
      if replay.record_li.is_empty() {
        if replay.torn {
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
        cache.checkpoint(root)?;
      }
    }
    cache.begin_session(root);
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
    if io.lock.is_some() {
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
    self.ensure_state_lock(root)?;
    let chunks_dir = Self::chunk_dir(root);
    let hot_li: Vec<(Rc<[ChunkMeta]>, u128)> = {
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
      (io.wal_bytes() > JOURNAL_COMPACT_BYTES, io.root.clone())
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

  /// Serializes the flat index into a compact big-endian buffer with a
  /// trailing 16-byte `ihash128` integrity tail. Chunk lists are excluded.
  #[must_use]
  pub fn to_bytes(&self) -> Vec<u8> {
    let cnt = self.entry_map.len();
    let mut cap = 5 + varint::encoded_len(cnt as u64) + STATE_TAIL_LEN;
    for path in self.entry_map.keys() {
      cap += varint::encoded_len(path.len() as u64) + path.len() + CACHE_META_WIRE_LEN;
    }
    let res = mpath_codec::encode_vec_uninit(cap, |w| {
      w.buf(&CACHE_MAGIC)?;
      w.u8(CACHE_VERSION)?;
      w.varint(cnt as u64)?;
      for (path, meta) in &self.entry_map {
        path.encode(w)?;
        meta.encode(w)?;
      }
      Ok(())
    });
    debug_assert!(res.is_ok(), "ChunkCache::to_bytes exceeded reserved cap");
    seal_state(res.unwrap_or_default())
  }

  /// Deserializes an index buffer, rejecting a truncated body or a bad
  /// integrity tail with [`Error::Protocol`].
  pub fn from_bytes(raw: &[u8]) -> Result<Self> {
    if raw.is_empty() {
      return Ok(Self::new());
    }
    let raw = open_state(raw)?;
    if raw.is_empty() {
      return Ok(Self::new());
    }
    let mut r = Reader::new(raw);
    let magic: [u8; 4] = r.array()?;
    if magic != CACHE_MAGIC {
      return Err(Error::Protocol);
    }
    let version = r.u8()?;
    if version != CACHE_VERSION {
      return Ok(Self::new());
    }
    let cnt = usize::try_from(r.varint()?).map_err(|_| CodecError::Truncated)?;
    if cnt > raw.len() {
      return Err(Error::Protocol);
    }
    let mut entry_map = HashMap::with_capacity(cnt.min(4096));
    for _ in 0..cnt {
      let path = String::decode(&mut r)?;
      let meta = CacheMeta::decode(&mut r)?;
      entry_map.insert(path, meta);
    }
    let mut key_ref_cnt: HashMap<u128, u32> = HashMap::with_capacity(entry_map.len());
    for meta in entry_map.values() {
      if meta.chunk_cnt > 0 {
        *key_ref_cnt.entry(meta.chunk_key).or_insert(0) += 1;
      }
    }
    Ok(Self {
      entry_map,
      key_ref_cnt,
      io: RefCell::new(CacheIo::default()),
    })
  }
}

fn encode_upsert(rel_path: &str, meta: &CacheMeta) -> Vec<u8> {
  let cap = 1 + varint::encoded_len(rel_path.len() as u64) + rel_path.len() + CACHE_META_WIRE_LEN;
  let res = mpath_codec::encode_vec_uninit(cap, |w| {
    w.u8(JOURNAL_OP_UPSERT)?;
    rel_path.encode(w)?;
    meta.encode(w)
  });
  res.unwrap_or_default()
}

fn encode_remove(rel_path: &str) -> Vec<u8> {
  let cap = 1 + varint::encoded_len(rel_path.len() as u64) + rel_path.len();
  let res = mpath_codec::encode_vec_uninit(cap, |w| {
    w.u8(JOURNAL_OP_REMOVE)?;
    rel_path.encode(w)
  });
  res.unwrap_or_default()
}

/// Fast 128-bit content digest for one CDC chunk (`ihash`, SIMD-accelerated).
#[must_use]
#[inline]
pub fn chunk_digest(data: &[u8]) -> [u8; 16] {
  hash128(data).to_be_bytes()
}

/// Computes the Willow-aligned BLAKE3 root and adaptive FastCDC chunks for an in-memory buffer.
#[must_use]
pub fn chunk_bytes(data: &[u8]) -> (PayloadDigest, Vec<ChunkMeta>) {
  let (_, avg_len, _) = adaptive_chunk_spec(data.len() as u64);
  chunk_bytes_with_avg(data, avg_len)
}

/// Computes the Willow-aligned BLAKE3 root and FastCDC chunks using a specific average chunk size.
#[must_use]
pub fn chunk_bytes_with_avg(data: &[u8], avg_len: usize) -> (PayloadDigest, Vec<ChunkMeta>) {
  let root = payload_root(data);
  if data.is_empty() {
    return (root, Vec::new());
  }
  let (min_len, avg_len, max_len) = chunk_spec_from_avg(avg_len);
  let mut cutter = StreamingCutter::new(min_len, avg_len, max_len);
  let mut chunk_li = Vec::with_capacity(data.len().div_ceil(avg_len));
  let mut offset = 0usize;
  while offset < data.len() {
    let Some(cut_len) = cutter.next_cut(&data[offset..], true) else {
      break;
    };
    let slice = &data[offset..offset + cut_len];
    chunk_li.push(ChunkMeta {
      len: cut_len as u32,
      digest: chunk_digest(slice),
    });
    offset += cut_len;
  }
  (root, chunk_li)
}

/// Stateful Gear cutter saving rolling position and hash across read refills so
/// incomplete window tails are never rescanned.
struct StreamingCutter {
  min_size: usize,
  avg_size: usize,
  max_size: usize,
  mask_s: u64,
  mask_l: u64,
  mask_s_ls: u64,
  mask_l_ls: u64,
  scanned_len: usize,
  hash: u64,
}

impl StreamingCutter {
  fn new(min_size: usize, avg_size: usize, max_size: usize) -> Self {
    let (mask_s, mask_l) = select_masks(avg_size);
    Self {
      min_size,
      avg_size,
      max_size,
      mask_s,
      mask_l,
      mask_s_ls: mask_s << 1,
      mask_l_ls: mask_l << 1,
      scanned_len: 0,
      hash: 0,
    }
  }

  #[inline]
  fn reset(&mut self) {
    self.scanned_len = 0;
    self.hash = 0;
  }

  fn next_cut(&mut self, buf: &[u8], eof: bool) -> Option<usize> {
    let avail = buf.len();
    if avail == 0 {
      return None;
    }
    if avail <= self.min_size {
      if eof {
        self.reset();
        return Some(avail);
      }
      return None;
    }

    let limit_total = avail.min(self.max_size);
    let mut pos = if self.scanned_len < self.min_size {
      self.min_size
    } else {
      self.scanned_len
    };
    let mut hash = self.hash;

    let limit1 = limit_total.min(self.avg_size) & !1;
    while pos < limit1 {
      // SAFETY: `pos + 1 < limit1 <= avail`, so both probes are in bounds.
      let (b0, b1) = unsafe { (*buf.get_unchecked(pos), *buf.get_unchecked(pos + 1)) };
      hash = (hash << 2).wrapping_add(GEAR_LS[usize::from(b0)]);
      if (hash & self.mask_s_ls) == 0 {
        self.reset();
        return Some(pos);
      }
      hash = hash.wrapping_add(GEAR[usize::from(b1)]);
      if (hash & self.mask_s) == 0 {
        self.reset();
        return Some(pos + 1);
      }
      pos += 2;
    }

    let limit2 = limit_total & !1;
    while pos < limit2 {
      // SAFETY: same bound as above with the relaxed masks.
      let (b0, b1) = unsafe { (*buf.get_unchecked(pos), *buf.get_unchecked(pos + 1)) };
      hash = (hash << 2).wrapping_add(GEAR_LS[usize::from(b0)]);
      if (hash & self.mask_l_ls) == 0 {
        self.reset();
        return Some(pos);
      }
      hash = hash.wrapping_add(GEAR[usize::from(b1)]);
      if (hash & self.mask_l) == 0 {
        self.reset();
        return Some(pos + 1);
      }
      pos += 2;
    }

    if limit_total == self.max_size {
      self.reset();
      return Some(self.max_size);
    }
    if eof {
      self.reset();
      return Some(avail);
    }
    self.scanned_len = pos;
    self.hash = hash;
    None
  }
}

fn hash_file_blake3_path_with_buf(
  path: &FsPath,
  expected_len: u64,
  buf: &mut Vec<u8>,
) -> Result<PayloadDigest> {
  let len = fs::metadata(path)?.len();
  if expected_len > 0 && len != expected_len {
    return Err(Error::UnexpectedEof);
  }
  let mut file = File::open(path)?.take(len);
  let buf_len = usize::try_from(len.min(256 * 1024)).unwrap_or(256 * 1024);
  let buf_len = buf_len.max(1);
  if buf.len() < buf_len {
    buf.resize(buf_len, 0);
  }
  let mut hasher = Hasher::new();
  loop {
    let n = file.read(&mut buf[..buf_len])?;
    if n == 0 {
      break;
    }
    hasher.update(&buf[..n]);
  }
  Ok(PayloadDigest::from(*hasher.finalize().as_bytes()))
}

fn hash_file_blake3_path(path: &FsPath, expected_len: u64) -> Result<PayloadDigest> {
  hash_file_blake3_path_with_buf(path, expected_len, &mut Vec::new())
}

/// Computes the exact BLAKE3 digest of a file on disk in one streaming pass.
pub fn hash_file_blake3(path: &FsPath) -> Result<PayloadDigest> {
  let len = fs::metadata(path)?.len();
  if len == 0 {
    return Ok(payload_root(&[]));
  }
  hash_file_blake3_path(path, 0)
}

/// Verifies a file on disk against its expected whole-file BLAKE3 root digest.
pub fn verify_file_blake3(path: &FsPath, expected_root: PayloadDigest) -> Result<()> {
  if hash_file_blake3(path)? == expected_root {
    Ok(())
  } else {
    Err(Error::DigestMismatch)
  }
}

/// Verifies a file while reusing a caller-owned read buffer across files.
pub(crate) fn verify_file_blake3_with_buf(
  path: &FsPath,
  expected_root: PayloadDigest,
  buf: &mut Vec<u8>,
) -> Result<()> {
  if hash_file_blake3_path_with_buf(path, 0, buf)? == expected_root {
    Ok(())
  } else {
    Err(Error::DigestMismatch)
  }
}

fn stream_cdc_from_open_file(
  file: &mut File,
  min_size: usize,
  avg_size: usize,
  max_size: usize,
  est_len: u64,
  chunk_buf: &mut Vec<u8>,
  mut hasher: Option<&mut Hasher>,
) -> Result<(Vec<ChunkMeta>, u64)> {
  file.seek(SeekFrom::Start(0))?;
  let window_cap = CDC_WINDOW.max(max_size);
  if chunk_buf.len() < window_cap {
    chunk_buf.resize(window_cap, 0);
  }
  let mut cutter = StreamingCutter::new(min_size, avg_size, max_size);
  let mut chunk_li = Vec::with_capacity((est_len as usize).div_ceil(avg_size));
  let mut filled = 0usize;
  let mut total_chunked = 0u64;
  let mut eof = false;

  while !eof || filled > 0 {
    while !eof && filled < window_cap {
      let read_cnt = match Read::read(file, &mut chunk_buf[filled..window_cap]) {
        Ok(n) => n,
        Err(err) if err.kind() == ErrorKind::Interrupted => continue,
        Err(err) => return Err(err.into()),
      };
      if read_cnt == 0 {
        eof = true;
        break;
      }
      filled += read_cnt;
    }
    if filled == 0 {
      break;
    }
    let mut consumed = 0usize;
    while let Some(cut_len) = cutter.next_cut(&chunk_buf[consumed..filled], eof) {
      let slice = &chunk_buf[consumed..consumed + cut_len];
      if let Some(h) = hasher.as_deref_mut() {
        h.update(slice);
      }
      chunk_li.push(ChunkMeta {
        len: u32::try_from(cut_len).unwrap_or(u32::MAX),
        digest: chunk_digest(slice),
      });
      total_chunked = total_chunked.saturating_add(cut_len as u64);
      consumed += cut_len;
      if consumed >= filled {
        break;
      }
    }
    if consumed < filled {
      chunk_buf.copy_within(consumed..filled, 0);
    }
    filled -= consumed;
  }

  if chunk_buf.len() > CDC_WINDOW {
    chunk_buf.truncate(CDC_WINDOW);
    chunk_buf.shrink_to(CDC_WINDOW);
  }
  Ok((chunk_li, total_chunked))
}

/// Streams a file from disk once, fusing FastCDC chunking, per-chunk
/// `ihash128` digests, and the whole-file BLAKE3 root in the same pass.
pub(crate) fn chunk_file_streaming_with_buf_and_avg(
  path: &FsPath,
  avg_override: Option<usize>,
  small_buf: &mut Vec<u8>,
  chunk_buf: &mut Vec<u8>,
) -> Result<(PayloadDigest, u32, Vec<ChunkMeta>)> {
  let mut file = File::open(path)?;
  let len = file.metadata()?.len();
  if len == 0 {
    return Ok((payload_root(&[]), 0, Vec::new()));
  }
  if len <= SMALL_FILE_MAX as u64 && avg_override.is_none() {
    small_buf.clear();
    small_buf.reserve(len as usize);
    Read::read_to_end(&mut file, small_buf)?;
    return Ok((payload_root(small_buf), 0, Vec::new()));
  }
  let (min_size, avg_size, max_size) = match avg_override {
    Some(avg) => chunk_spec_from_avg(avg),
    None => adaptive_chunk_spec(len),
  };
  let avg_u32 = u32::try_from(avg_size).unwrap_or(CHUNK_AVG_MAX as u32);

  let mut hasher = Hasher::new();
  let (chunk_li, total_chunked) = stream_cdc_from_open_file(
    &mut file,
    min_size,
    avg_size,
    max_size,
    len,
    chunk_buf,
    Some(&mut hasher),
  )?;
  if total_chunked != len {
    return Err(IoError::new(ErrorKind::InvalidData, "file size changed while hashing").into());
  }
  let root = PayloadDigest::from(*hasher.finalize().as_bytes());
  Ok((root, avg_u32, chunk_li))
}

/// Streams a file from disk in bounded memory to compute its BLAKE3 root and
/// adaptive FastCDC chunk list (called on compute worker threads).
pub fn chunk_file_streaming(path: &FsPath) -> Result<(PayloadDigest, Vec<ChunkMeta>)> {
  let mut small_buf = Vec::new();
  let mut chunk_buf = Vec::new();
  let (root, _, chunk_li) =
    chunk_file_streaming_with_buf_and_avg(path, None, &mut small_buf, &mut chunk_buf)?;
  Ok((root, chunk_li))
}

/// Streams a file from disk using an explicit target average chunk size (used
/// when re-chunking a local baseline whose size tier differs from the peer's).
pub fn chunk_file_with_avg(
  path: &FsPath,
  avg_len: usize,
) -> Result<(PayloadDigest, Vec<ChunkMeta>)> {
  let mut small_buf = Vec::new();
  let mut chunk_buf = Vec::new();
  let (root, _, chunk_li) =
    chunk_file_streaming_with_buf_and_avg(path, Some(avg_len), &mut small_buf, &mut chunk_buf)?;
  Ok((root, chunk_li))
}

/// Verifies a single chunk payload against its expected fast block digest.
pub fn verify_chunk_digest(data: &[u8], expect: &[u8; 16]) -> Result<()> {
  if chunk_digest(data) == *expect {
    Ok(())
  } else {
    Err(Error::DigestMismatch)
  }
}

/// One step in reconstructing a target file from local reusable chunks and remote fetches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeltaStep {
  CopyLocal {
    dst_offset: u64,
    src_offset: u64,
    len: u32,
  },
  FetchRemote {
    chunk_index: u32,
    dst_offset: u64,
    len: u32,
    digest: [u8; 16],
  },
}

/// Reconstruction plan comparing a remote chunk list against local reusable chunks.
#[derive(Clone, Debug, Default)]
pub struct DeltaPlan {
  pub step_li: Vec<DeltaStep>,
  pub missing_index_li: Vec<u32>,
  pub total_chunk_cnt: u32,
  pub reused_len: u64,
}

/// Matches `remote_chunk_li` against `local_chunk_li` at ANY offset, maximizing
/// local byte reuse across tail appends and mid-file inserts.
#[must_use]
pub fn build_delta_plan(remote_chunk_li: &[ChunkMeta], local_chunk_li: &[ChunkMeta]) -> DeltaPlan {
  let mut local_map: HashMap<[u8; 16], (u64, u32)> = HashMap::with_capacity(local_chunk_li.len());
  let mut local_off = 0u64;
  for local in local_chunk_li {
    local_map
      .entry(local.digest)
      .or_insert((local_off, local.len));
    local_off = local_off.saturating_add(u64::from(local.len));
  }

  let total_chunk_cnt = u32::try_from(remote_chunk_li.len()).unwrap_or(u32::MAX);
  let mut step_li = Vec::with_capacity(remote_chunk_li.len());
  let mut missing_index_li = Vec::new();
  let mut reused_len = 0u64;
  let mut remote_off = 0u64;

  for (idx, remote) in remote_chunk_li.iter().enumerate() {
    if let Some(&(src_offset, src_len)) = local_map.get(&remote.digest)
      && src_len == remote.len
    {
      reused_len = reused_len.saturating_add(u64::from(remote.len));
      step_li.push(DeltaStep::CopyLocal {
        dst_offset: remote_off,
        src_offset,
        len: remote.len,
      });
    } else {
      let chunk_index = u32::try_from(idx).unwrap_or(u32::MAX);
      missing_index_li.push(chunk_index);
      step_li.push(DeltaStep::FetchRemote {
        chunk_index,
        dst_offset: remote_off,
        len: remote.len,
        digest: remote.digest,
      });
    }
    remote_off = remote_off.saturating_add(u64::from(remote.len));
  }

  DeltaPlan {
    step_li,
    missing_index_li,
    total_chunk_cnt,
    reused_len,
  }
}
