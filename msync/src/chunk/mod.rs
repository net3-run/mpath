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
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_vec,
  encode_vec, varint,
};

use crate::{
  Error, Result,
  cache_store::{
    BlobStore, CHUNK_BLOB_DIR, DEFAULT_BLOB_LRU_CAP, GcStats, JOURNAL_COMPACT_BYTES,
    JOURNAL_FILE_NAME, Wal, blob_key, gc_dir, write_atomic, write_blob,
  },
  gear::{GEAR, GEAR_LS, select_masks},
  ignore::STATE_DIR,
  model::{PayloadDigest, payload_root},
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
    encode_vec(w, &self.chunk_li)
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
  /// A read-only handle (`--dry-run`) keeps mutations in memory: it never
  /// writes blobs, journals, checkpoints or the writer lock.
  read_only: bool,
}

impl CacheIo {
  fn append(&mut self, body: &[u8]) {
    if self.read_only {
      return;
    }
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

mod cache;
mod cdc;
mod record;

pub use cdc::{
  chunk_bytes, chunk_bytes_with_avg, chunk_digest, chunk_file_streaming, chunk_file_with_avg,
  hash_file_blake3, verify_chunk_digest, verify_file_blake3,
};
pub(crate) use cdc::{chunk_file_streaming_with_buf_and_avg, verify_file_blake3_with_buf};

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
