#[cfg(unix)]
use std::os::unix::fs::FileExt;
use std::{
  borrow::Cow,
  fs::File,
  io::{ErrorKind, Read, Seek, SeekFrom},
  path::{Path as FsPath, PathBuf},
  rc::Rc,
  thread::{available_parallelism, scope},
};

use blake3::{
  Hasher,
  hazmat::{ChainingValue, HasherExt, Mode, merge_subtrees_non_root, merge_subtrees_root},
};
use fastcdc::v2020::{FastCDC, Normalization, get_gear_with_seed, select_masks};
use ihash::{HashMap, HashMapExt, hash128};
use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, varint,
};

use crate::{
  Error, Result,
  ignore::STATE_DIR,
  model::{PayloadDigest, decode_vec, encode_vec, payload_root},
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
const PARALLEL_HASH_MIN: u64 = 16 * 1024 * 1024;
const BLAKE3_STRIPE_LEN: usize = 4 * 1024 * 1024;
const BLAKE3_READ_BUF: usize = 256 * 1024;
const PARALLEL_HASH_WORKER_MAX: usize = 4;

const CACHE_MAGIC: [u8; 4] = *b"MPSC";
const CACHE_VERSION: u8 = 3;
const CACHE_FILE_NAME: &str = "chunk_cache.bin";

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

  /// Returns the cached entry regardless of mtime/size (used to detect delta baselines).
  #[must_use]
  pub fn get_entry(&self, rel_path: &str) -> Option<&FileChunkIndex> {
    self.entry_map.get(rel_path)
  }

  /// Looks up a cached index only if `(mtime_ns, size, chunk_avg_len)` matches disk.
  #[must_use]
  pub fn get_if_fresh(&self, rel_path: &str, mtime_ns: u64, size: u64) -> Option<&FileChunkIndex> {
    let idx = self.entry_map.get(rel_path)?;
    let expected_avg = if size == 0 || size as usize <= SMALL_FILE_MAX {
      0
    } else {
      u32::try_from(adaptive_chunk_spec(size).1).unwrap_or(CHUNK_AVG_MAX as u32)
    };
    if idx.mtime_ns == mtime_ns && idx.size == size && idx.chunk_avg_len == expected_avg {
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
        + 52
        + varint::encoded_len(idx.chunk_li.len() as u64)
        + idx.chunk_li.len() * 20;
    }
    let res = mpath_codec::encode_vec_uninit(cap, |w| {
      w.buf(&CACHE_MAGIC)?;
      w.u8(CACHE_VERSION)?;
      w.varint(cnt as u64)?;
      for (path, idx) in &self.entry_map {
        path.encode(w)?;
        idx.encode(w)?;
      }
      Ok(())
    });
    debug_assert!(res.is_ok(), "ChunkCache::to_bytes exceeded reserved cap");
    res.unwrap_or_default()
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
  let chunker = FastCDC::new(data, min_len, avg_len, max_len);
  let mut chunk_li = Vec::with_capacity(data.len().div_ceil(avg_len));
  for cut in chunker {
    let slice = &data[cut.offset..cut.offset + cut.length];
    chunk_li.push(ChunkMeta {
      len: cut.length as u32,
      digest: chunk_digest(slice),
    });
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
  gear: &'static [u64; 256],
  gear_ls: &'static [u64; 256],
  scanned_len: usize,
  hash: u64,
}

fn static_gear_pair() -> (&'static [u64; 256], &'static [u64; 256]) {
  let (Cow::Borrowed(gear), Cow::Borrowed(gear_ls)) = get_gear_with_seed(0) else {
    unreachable!("seed=0 always returns borrowed static tables");
  };
  let gear_arr: &'static [u64; 256] = gear.try_into().expect("GEAR table has 256 entries");
  let gear_ls_arr: &'static [u64; 256] = gear_ls.try_into().expect("GEAR_LS table has 256 entries");
  (gear_arr, gear_ls_arr)
}

impl StreamingCutter {
  fn new(min_size: usize, avg_size: usize, max_size: usize) -> Self {
    let (mask_s, mask_l) = select_masks(avg_size, Normalization::Level1);
    let (gear, gear_ls) = static_gear_pair();
    Self {
      min_size,
      avg_size,
      max_size,
      mask_s,
      mask_l,
      mask_s_ls: mask_s << 1,
      mask_l_ls: mask_l << 1,
      gear,
      gear_ls,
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
      hash = (hash << 2).wrapping_add(self.gear_ls[usize::from(buf[pos])]);
      if (hash & self.mask_s_ls) == 0 {
        self.reset();
        return Some(pos);
      }
      hash = hash.wrapping_add(self.gear[usize::from(buf[pos + 1])]);
      if (hash & self.mask_s) == 0 {
        self.reset();
        return Some(pos + 1);
      }
      pos += 2;
    }

    let limit2 = limit_total & !1;
    while pos < limit2 {
      hash = (hash << 2).wrapping_add(self.gear_ls[usize::from(buf[pos])]);
      if (hash & self.mask_l_ls) == 0 {
        self.reset();
        return Some(pos);
      }
      hash = hash.wrapping_add(self.gear[usize::from(buf[pos + 1])]);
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

fn merge_stripe_cv(cv_li: &[ChainingValue]) -> ChainingValue {
  if cv_li.len() == 1 {
    return cv_li[0];
  }
  let left_cnt = cv_li.len().div_ceil(2).next_power_of_two();
  let left = merge_stripe_cv(&cv_li[..left_cnt]);
  let right = merge_stripe_cv(&cv_li[left_cnt..]);
  merge_subtrees_non_root(&left, &right, Mode::Hash)
}

fn merge_stripe_root(cv_li: &[ChainingValue]) -> PayloadDigest {
  debug_assert!(cv_li.len() >= 2);
  let left_cnt = cv_li.len().div_ceil(2).next_power_of_two();
  let left = merge_stripe_cv(&cv_li[..left_cnt]);
  let right = merge_stripe_cv(&cv_li[left_cnt..]);
  PayloadDigest::from(*merge_subtrees_root(&left, &right, Mode::Hash).as_bytes())
}

#[cfg(unix)]
fn read_exact_at_file(file: &File, mut offset: u64, mut dst: &mut [u8]) -> Result<()> {
  while !dst.is_empty() {
    match file.read_at(dst, offset) {
      Ok(0) => return Err(Error::UnexpectedEof),
      Ok(n) => {
        offset += n as u64;
        dst = &mut dst[n..];
      }
      Err(err) if err.kind() == ErrorKind::Interrupted => continue,
      Err(err) => return Err(err.into()),
    }
  }
  Ok(())
}

fn hash_stripe_range_unix(
  file: &File,
  file_len: u64,
  start_stripe: usize,
  end_stripe: usize,
  buf: &mut [u8],
) -> Result<Vec<ChainingValue>> {
  #[cfg(unix)]
  {
    let mut out = Vec::with_capacity(end_stripe.saturating_sub(start_stripe));
    for stripe_idx in start_stripe..end_stripe {
      let stripe_off = (stripe_idx as u64) * (BLAKE3_STRIPE_LEN as u64);
      let stripe_end = stripe_off
        .saturating_add(BLAKE3_STRIPE_LEN as u64)
        .min(file_len);
      let mut hasher = Hasher::new();
      hasher.set_input_offset(stripe_off);
      let mut pos = stripe_off;
      while pos < stripe_end {
        let take = usize::try_from(stripe_end - pos)
          .unwrap_or(buf.len())
          .min(buf.len());
        read_exact_at_file(file, pos, &mut buf[..take])?;
        hasher.update(&buf[..take]);
        pos += take as u64;
      }
      out.push(hasher.finalize_non_root());
    }
    Ok(out)
  }
  #[cfg(not(unix))]
  {
    let _ = (file, file_len, start_stripe, end_stripe, buf);
    Err(Error::Protocol)
  }
}

fn hash_stripe_range_seek(
  path: &FsPath,
  file_len: u64,
  start_stripe: usize,
  end_stripe: usize,
  buf: &mut [u8],
) -> Result<Vec<ChainingValue>> {
  let mut file = File::open(path)?;
  let start_off = (start_stripe as u64) * (BLAKE3_STRIPE_LEN as u64);
  file.seek(SeekFrom::Start(start_off))?;
  let mut out = Vec::with_capacity(end_stripe.saturating_sub(start_stripe));
  for stripe_idx in start_stripe..end_stripe {
    let stripe_off = (stripe_idx as u64) * (BLAKE3_STRIPE_LEN as u64);
    let stripe_end = stripe_off
      .saturating_add(BLAKE3_STRIPE_LEN as u64)
      .min(file_len);
    let mut hasher = Hasher::new();
    hasher.set_input_offset(stripe_off);
    let mut pos = stripe_off;
    while pos < stripe_end {
      let take = usize::try_from(stripe_end - pos)
        .unwrap_or(buf.len())
        .min(buf.len());
      let mut done = 0usize;
      while done < take {
        match Read::read(&mut file, &mut buf[done..take]) {
          Ok(0) => return Err(Error::UnexpectedEof),
          Ok(n) => done += n,
          Err(err) if err.kind() == ErrorKind::Interrupted => continue,
          Err(err) => return Err(err.into()),
        }
      }
      hasher.update(&buf[..take]);
      pos += take as u64;
    }
    out.push(hasher.finalize_non_root());
  }
  Ok(out)
}

fn hash_file_blake3_parallel(path: &FsPath, file: &File, file_len: u64) -> Result<PayloadDigest> {
  let stripe_cnt =
    usize::try_from(file_len.div_ceil(BLAKE3_STRIPE_LEN as u64)).map_err(|_| Error::Protocol)?;
  let workers = available_parallelism()
    .map(usize::from)
    .unwrap_or(1)
    .min(PARALLEL_HASH_WORKER_MAX)
    .min(stripe_cnt);
  if workers <= 1 || stripe_cnt <= 1 {
    return hash_file_blake3_serial(file, file_len);
  }
  let use_unix = cfg!(unix);
  let res: Result<Vec<ChainingValue>> = scope(|s| {
    let mut handle_li = Vec::with_capacity(workers);
    for worker_idx in 0..workers {
      let start = (worker_idx * stripe_cnt) / workers;
      let end = ((worker_idx + 1) * stripe_cnt) / workers;
      handle_li.push(s.spawn(move || {
        let mut buf = vec![0u8; BLAKE3_READ_BUF];
        if use_unix {
          hash_stripe_range_unix(file, file_len, start, end, &mut buf)
        } else {
          hash_stripe_range_seek(path, file_len, start, end, &mut buf)
        }
      }));
    }
    let mut all_cv = Vec::with_capacity(stripe_cnt);
    for handle in handle_li {
      let part = handle.join().map_err(|_| Error::ChannelClosed)??;
      all_cv.extend(part);
    }
    Ok(all_cv)
  });
  let all_cv = res?;
  if all_cv.len() == 1 {
    Ok(hash_file_blake3_serial(file, file_len)?)
  } else {
    Ok(merge_stripe_root(&all_cv))
  }
}

fn hash_file_blake3_serial(mut file: &File, expected_len: u64) -> Result<PayloadDigest> {
  file.seek(SeekFrom::Start(0))?;
  let mut hasher = Hasher::new();
  let mut buf = vec![0u8; BLAKE3_READ_BUF];
  let mut seen = 0u64;
  loop {
    let n = match Read::read(&mut file, &mut buf) {
      Ok(0) => break,
      Ok(n) => n,
      Err(err) if err.kind() == ErrorKind::Interrupted => continue,
      Err(err) => return Err(err.into()),
    };
    seen = seen.saturating_add(n as u64);
    hasher.update(&buf[..n]);
  }
  if expected_len > 0 && seen != expected_len {
    return Err(Error::UnexpectedEof);
  }
  Ok(PayloadDigest::from(*hasher.finalize().as_bytes()))
}

/// Computes the exact BLAKE3 digest of a file on disk using striped parallel
/// `blake3::hazmat` hashing for large files (`>= 16 MiB`).
pub fn hash_file_blake3(path: &FsPath) -> Result<PayloadDigest> {
  let file = File::open(path)?;
  let len = file.metadata()?.len();
  if len == 0 {
    return Ok(payload_root(&[]));
  }
  if len >= PARALLEL_HASH_MIN {
    hash_file_blake3_parallel(path, &file, len)
  } else {
    hash_file_blake3_serial(&file, 0)
  }
}

/// Verifies a file on disk against its expected whole-file BLAKE3 root digest.
pub fn verify_file_blake3(path: &FsPath, expected_root: PayloadDigest) -> Result<()> {
  if hash_file_blake3(path)? == expected_root {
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

/// Streams a file from disk computing its BLAKE3 root, chosen average chunk
/// length, and FastCDC chunk list.
///
/// Large files (`>= 16 MiB`) overlap parallel striped BLAKE3 hashing with a
/// rolling-state [`StreamingCutter`] scan so tail bytes are never rescanned.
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

  if len >= PARALLEL_HASH_MIN && available_parallelism().map(usize::from).unwrap_or(1) > 1 {
    let file_ref = &file;
    let mut cdc_file = File::open(path)?;
    let (hash_res, cdc_res) = scope(|s| {
      let h = s.spawn(move || hash_file_blake3_parallel(path, file_ref, len));
      let cdc = stream_cdc_from_open_file(
        &mut cdc_file,
        min_size,
        avg_size,
        max_size,
        len,
        chunk_buf,
        None,
      );
      let joined = match h.join() {
        Ok(res) => res,
        Err(_) => Err(Error::ChannelClosed),
      };
      (joined, cdc)
    });
    if let (Ok(root), Ok((chunk_li, total_chunked))) = (hash_res, cdc_res)
      && total_chunked == len
    {
      return Ok((root, avg_u32, chunk_li));
    }
  }

  let mut hasher = Hasher::new();
  let (chunk_li, _) = stream_cdc_from_open_file(
    &mut file,
    min_size,
    avg_size,
    max_size,
    len,
    chunk_buf,
    Some(&mut hasher),
  )?;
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
