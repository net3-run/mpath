use std::{
  fs::File,
  io::Read,
  path::{Path as FsPath, PathBuf},
  rc::Rc,
};

use blake3::Hasher;
use fastcdc::v2020::FastCDC;
use ihash::{HashMap, HashMapExt, hash128};
use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, varint,
};

use crate::{
  Error, Result,
  ignore::STATE_DIR,
  model::{PayloadDigest, decode_vec, encode_vec, payload_root, verify_tree},
};

/// Minimum FastCDC chunk size (16 KiB).
pub const CHUNK_MIN_LEN: usize = 16 * 1024;
/// Average FastCDC chunk size (64 KiB).
pub const CHUNK_AVG_LEN: usize = 64 * 1024;
/// Maximum FastCDC chunk size (256 KiB).
pub const CHUNK_MAX_LEN: usize = 256 * 1024;
/// Small files at or below this threshold are consolidated into `PackBatch`.
pub const SMALL_FILE_MAX: usize = 32 * 1024;

/// Sliding scan window reused across large-file CDC passes (2 MiB).
const CDC_WINDOW: usize = 2 * 1024 * 1024;

const CACHE_MAGIC: [u8; 4] = *b"MPSC";
const CACHE_VERSION: u8 = 2;
const CACHE_FILE_NAME: &str = "chunk_cache.bin";

/// Single content-defined chunk boundary and fast 128-bit block digest.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ChunkMeta {
  pub offset: u64,
  pub len: u32,
  pub digest: [u8; 16],
}

impl Encode for ChunkMeta {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u64_be(self.offset)?;
    w.u32_be(self.len)?;
    w.buf(&self.digest)
  }
}

impl<'de> Decode<'de> for ChunkMeta {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      offset: r.u64_be()?,
      len: r.u32_be()?,
      digest: r.array()?,
    })
  }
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

/// Cached FastCDC chunk index for one local file keyed by `(mtime_ns, size)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChunkIndex {
  pub mtime_ns: u64,
  pub size: u64,
  pub root_digest: PayloadDigest,
  pub chunk_li: Rc<[ChunkMeta]>,
}

impl Encode for FileChunkIndex {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u64_be(self.mtime_ns)?;
    w.u64_be(self.size)?;
    self.root_digest.encode(w)?;
    encode_vec(&self.chunk_li, w)
  }
}

impl<'de> Decode<'de> for FileChunkIndex {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let mtime_ns = r.u64_be()?;
    let size = r.u64_be()?;
    let root_digest = PayloadDigest::decode(r)?;
    let chunk_vec: Vec<ChunkMeta> = decode_vec(r)?;
    Ok(Self {
      mtime_ns,
      size,
      root_digest,
      chunk_li: rc_chunk_li(chunk_vec),
    })
  }
}

/// Persistent FastCDC index cache stored under `<root>/.msync/chunk_cache.bin`.
#[derive(Clone, Debug, Default)]
pub struct ChunkCache {
  entry_map: HashMap<String, FileChunkIndex>,
}

impl ChunkCache {
  /// Creates an empty cache.
  #[must_use]
  pub fn new() -> Self {
    Self {
      entry_map: HashMap::new(),
    }
  }

  /// Canonical cache file path inside `<root>/.msync/`.
  #[must_use]
  pub fn cache_path(root: &FsPath) -> PathBuf {
    root.join(STATE_DIR).join(CACHE_FILE_NAME)
  }

  /// Looks up a cached index only if `(mtime_ns, size)` matches the file on disk.
  #[must_use]
  pub fn get_if_fresh(&self, rel_path: &str, mtime_ns: u64, size: u64) -> Option<&FileChunkIndex> {
    let idx = self.entry_map.get(rel_path)?;
    if idx.mtime_ns == mtime_ns && idx.size == size {
      Some(idx)
    } else {
      None
    }
  }

  /// Inserts or updates a file's cached chunk index.
  pub fn upsert(&mut self, rel_path: String, index: FileChunkIndex) {
    self.entry_map.insert(rel_path, index);
  }

  /// Removes a file entry from the cache.
  pub fn remove(&mut self, rel_path: &str) {
    self.entry_map.remove(rel_path);
  }

  /// Serializes the cache into a compact big-endian binary buffer.
  #[must_use]
  pub fn to_bytes(&self) -> Vec<u8> {
    let cnt = self.entry_map.len();
    let mut cap = 5 + varint::encoded_len(cnt as u64);
    for (path, idx) in &self.entry_map {
      cap += varint::encoded_len(path.len() as u64)
        + path.len()
        + 48
        + varint::encoded_len(idx.chunk_li.len() as u64)
        + idx.chunk_li.len() * 28;
    }
    let mut buf = vec![0u8; cap];
    let mut w = Writer::new(&mut buf);
    let _ = w.buf(&CACHE_MAGIC);
    let _ = w.u8(CACHE_VERSION);
    let _ = w.varint(cnt as u64);
    for (path, idx) in &self.entry_map {
      let _ = path.encode(&mut w);
      let _ = idx.encode(&mut w);
    }
    let pos = w.position();
    buf.truncate(pos);
    buf
  }

  /// Deserializes a cache buffer, returning an empty cache on version mismatch.
  pub fn from_bytes(raw: &[u8]) -> Result<Self> {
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
    let mut entry_map = HashMap::with_capacity(cnt.min(4096));
    for _ in 0..cnt {
      let path = String::decode(&mut r)?;
      let idx = FileChunkIndex::decode(&mut r)?;
      entry_map.insert(path, idx);
    }
    Ok(Self { entry_map })
  }
}

/// Fast 128-bit content digest for one CDC chunk (`ihash`, SIMD-accelerated).
#[must_use]
#[inline]
pub fn chunk_digest(data: &[u8]) -> [u8; 16] {
  hash128(data).to_be_bytes()
}

/// Computes the Willow-aligned BLAKE3 root and FastCDC chunks for an in-memory buffer.
#[must_use]
pub fn chunk_bytes(data: &[u8]) -> (PayloadDigest, Vec<ChunkMeta>) {
  let root = payload_root(data);
  if data.is_empty() {
    return (root, Vec::new());
  }
  let chunker = FastCDC::new(data, CHUNK_MIN_LEN, CHUNK_AVG_LEN, CHUNK_MAX_LEN);
  let mut chunk_li = Vec::with_capacity(data.len().div_ceil(CHUNK_AVG_LEN));
  for cut in chunker {
    let slice = &data[cut.offset..cut.offset + cut.length];
    chunk_li.push(ChunkMeta {
      offset: cut.offset as u64,
      len: cut.length as u32,
      digest: chunk_digest(slice),
    });
  }
  (root, chunk_li)
}

/// Appends every complete CDC cut inside `data` to `chunk_li`, returning the
/// number of consumed bytes to shift out of the sliding window.
///
/// `eof == false` deliberately retains the trailing cut at `data.len()` because
/// FastCDC forces a boundary there; it must be rescanned once more bytes arrive.
fn scan_window(
  data: &[u8],
  base_offset: u64,
  eof: bool,
  hasher: &mut Hasher,
  chunk_li: &mut Vec<ChunkMeta>,
) -> usize {
  let mut consumed = 0usize;
  for cut in FastCDC::new(data, CHUNK_MIN_LEN, CHUNK_AVG_LEN, CHUNK_MAX_LEN) {
    let end = cut.offset.saturating_add(cut.length);
    if end > data.len() {
      break;
    }
    if end == data.len() && !eof {
      break;
    }
    let slice = &data[cut.offset..end];
    hasher.update(slice);
    chunk_li.push(ChunkMeta {
      offset: base_offset.saturating_add(cut.offset as u64),
      len: cut.length as u32,
      digest: chunk_digest(slice),
    });
    consumed = end;
  }
  consumed
}

/// Streams a file from disk computing its BLAKE3 root and FastCDC chunk list.
///
/// Large files are scanned through a reusable sliding window (`chunk_buf`) so
/// each chunk is hashed in place without per-chunk allocation or copying;
/// files at or below `SMALL_FILE_MAX` are read whole into `small_buf`.
pub(crate) fn chunk_file_streaming_with_buf(
  path: &FsPath,
  small_buf: &mut Vec<u8>,
  chunk_buf: &mut Vec<u8>,
) -> Result<(PayloadDigest, Vec<ChunkMeta>)> {
  let mut file = File::open(path)?;
  let len = file.metadata()?.len();
  if len == 0 {
    return Ok((payload_root(&[]), Vec::new()));
  }
  if len <= SMALL_FILE_MAX as u64 {
    small_buf.clear();
    small_buf.reserve(len as usize);
    Read::read_to_end(&mut file, small_buf)?;
    return Ok((payload_root(small_buf), Vec::new()));
  }
  if chunk_buf.len() < CDC_WINDOW {
    chunk_buf.resize(CDC_WINDOW, 0);
  }
  let mut hasher = Hasher::new();
  let mut chunk_li = Vec::with_capacity((len as usize).div_ceil(CHUNK_AVG_LEN));
  let mut base_offset = 0u64;
  let mut filled = 0usize;
  let mut eof = false;
  while !eof {
    while filled < CDC_WINDOW {
      let read_cnt = Read::read(&mut file, &mut chunk_buf[filled..CDC_WINDOW])?;
      if read_cnt == 0 {
        eof = true;
        break;
      }
      filled += read_cnt;
    }
    if filled == 0 {
      break;
    }
    let consumed = scan_window(
      &chunk_buf[..filled],
      base_offset,
      eof,
      &mut hasher,
      &mut chunk_li,
    );
    if eof && consumed == 0 {
      // Defensive fallback: emit the final short tail as one chunk.
      let slice = &chunk_buf[..filled];
      hasher.update(slice);
      chunk_li.push(ChunkMeta {
        offset: base_offset,
        len: u32::try_from(filled).unwrap_or(u32::MAX),
        digest: chunk_digest(slice),
      });
      break;
    }
    if consumed < filled {
      chunk_buf.copy_within(consumed..filled, 0);
    }
    filled -= consumed;
    base_offset = base_offset.saturating_add(consumed as u64);
  }
  let root = PayloadDigest::from(*hasher.finalize().as_bytes());
  Ok((root, chunk_li))
}

/// Streams a file from disk in O(1) memory to compute its BLAKE3 root and
/// FastCDC chunk list (called on compute worker threads).
pub fn chunk_file_streaming(path: &FsPath) -> Result<(PayloadDigest, Vec<ChunkMeta>)> {
  let mut small_buf = Vec::new();
  let mut chunk_buf = Vec::new();
  chunk_file_streaming_with_buf(path, &mut small_buf, &mut chunk_buf)
}

/// Verifies an in-memory buffer against its expected Willow BLAKE3 root.
pub fn verify_bytes_root(data: &[u8], expect: PayloadDigest) -> Result<()> {
  verify_tree(data, expect)
}

/// Verifies a single chunk payload against its expected fast block digest.
pub fn verify_chunk_digest(data: &[u8], expect: &[u8; 16]) -> Result<()> {
  if chunk_digest(data) == *expect {
    Ok(())
  } else {
    Err(Error::DigestMismatch)
  }
}

/// Streams a file on a compute worker to verify its full BLAKE3 root.
pub fn verify_file_root(path: &FsPath, expect: PayloadDigest) -> Result<()> {
  let mut file = File::open(path)?;
  let mut hasher = Hasher::new();
  let mut buf = vec![0u8; CHUNK_AVG_LEN];
  loop {
    let n = Read::read(&mut file, &mut buf)?;
    if n == 0 {
      break;
    }
    hasher.update(&buf[..n]);
  }
  let got = PayloadDigest::from(*hasher.finalize().as_bytes());
  if got == expect {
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
  pub missing_len: u64,
}

/// Matches `remote_chunk_li` against `local_chunk_li` at ANY offset, maximizing
/// local byte reuse across tail appends and mid-file inserts.
#[must_use]
pub fn build_delta_plan(remote_chunk_li: &[ChunkMeta], local_chunk_li: &[ChunkMeta]) -> DeltaPlan {
  let mut local_map: HashMap<[u8; 16], (u64, u32)> = HashMap::with_capacity(local_chunk_li.len());
  for local in local_chunk_li {
    local_map
      .entry(local.digest)
      .or_insert((local.offset, local.len));
  }

  let total_chunk_cnt = u32::try_from(remote_chunk_li.len()).unwrap_or(u32::MAX);
  let mut step_li = Vec::with_capacity(remote_chunk_li.len());
  let mut missing_index_li = Vec::new();
  let mut reused_len = 0u64;
  let mut missing_len = 0u64;

  for (idx, remote) in remote_chunk_li.iter().enumerate() {
    if let Some(&(src_offset, src_len)) = local_map.get(&remote.digest)
      && src_len == remote.len
    {
      reused_len = reused_len.saturating_add(u64::from(remote.len));
      step_li.push(DeltaStep::CopyLocal {
        dst_offset: remote.offset,
        src_offset,
        len: remote.len,
      });
    } else {
      let chunk_index = u32::try_from(idx).unwrap_or(u32::MAX);
      missing_len = missing_len.saturating_add(u64::from(remote.len));
      missing_index_li.push(chunk_index);
      step_li.push(DeltaStep::FetchRemote {
        chunk_index,
        dst_offset: remote.offset,
        len: remote.len,
        digest: remote.digest,
      });
    }
  }

  DeltaPlan {
    step_li,
    missing_index_li,
    total_chunk_cnt,
    reused_len,
    missing_len,
  }
}
