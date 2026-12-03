//! FastCDC chunking, BLAKE3 file hashing and in-memory chunk bytes.

use super::*;

type ChunkFileOut = (PayloadDigest, u32, Vec<ChunkMeta>);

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

#[expect(
  clippy::too_many_arguments,
  reason = "streaming CDC needs the open file, chunk bounds, reusable buffer, and hasher"
)]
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
) -> Result<ChunkFileOut> {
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
