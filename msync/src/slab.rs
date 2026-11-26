use std::{cell::RefCell, mem, time::Instant};

use autozstd::{
  Adaptive, Choice, Error as AutozstdError, Level, Type, decode_limit, encode as encode_envelope,
  encode_owned,
};
use bytes::Bytes;
use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, varint,
};
use mzstd::{DecodeError, DecodeLimits, DecoderConfig, Decompressor, FrameFormat, FrameMode};

use crate::{
  Error, Result,
  chunk::SMALL_FILE_MAX,
  model::{PayloadDigest, decode_bytes, decode_vec, encode_bytes, encode_vec},
};

/// Target size for consolidated small-file super-slabs (256 KiB).
pub const PACK_BATCH_TARGET: usize = 256 * 1024;
/// Maximum encoded size for a single `PackBatch` super-slab (512 KiB).
pub const PACK_BATCH_MAX: usize = 512 * 1024;
/// Maximum decompressed frame limit for safety (16 MiB).
pub const DECODE_LIMIT_MAX: usize = 16 * 1024 * 1024;
const PACK_BATCH_VERSION: u8 = 1;
/// Fixed entry tail: `mtime_ns` (8) + digest (32) + offset (4) + len (4).
const ENTRY_TAIL_LEN: usize = 8 + 32 + 4 + 4;
/// Inputs shorter than this are not timed; clock noise would poison the estimates.
const MIN_OBSERVE_LEN: usize = 8 * 1024;

/// Header metadata for one small file packed inside a [`PackBatch`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackBatchEntry {
  pub rel_path: String,
  pub mtime_ns: u64,
  pub digest: PayloadDigest,
  pub offset: u32,
  pub len: u32,
}

impl PackBatchEntry {
  #[must_use]
  pub fn encoded_len(&self) -> usize {
    varint::encoded_len(self.rel_path.len() as u64) + self.rel_path.len() + ENTRY_TAIL_LEN
  }
}

impl Encode for PackBatchEntry {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    self.rel_path.encode(w)?;
    w.u64_be(self.mtime_ns)?;
    self.digest.encode(w)?;
    w.u32_be(self.offset)?;
    w.u32_be(self.len)
  }
}

impl<'de> Decode<'de> for PackBatchEntry {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      rel_path: String::decode(r)?,
      mtime_ns: r.u64_be()?,
      digest: PayloadDigest::decode(r)?,
      offset: r.u32_be()?,
      len: r.u32_be()?,
    })
  }
}

/// Slices one entry out of `body`, enforcing bounds and the BLAKE3 digest.
fn slice_and_verify_entry(body: &Bytes, entry: &PackBatchEntry) -> Result<Bytes> {
  let start = usize::try_from(entry.offset).map_err(|_| Error::Protocol)?;
  let len = usize::try_from(entry.len).map_err(|_| Error::Protocol)?;
  if len > SMALL_FILE_MAX {
    return Err(Error::PackBatchOverflow);
  }
  let end = start.checked_add(len).ok_or(Error::Protocol)?;
  if end > body.len() {
    return Err(Error::Protocol);
  }
  let slice = body.slice(start..end);
  if PayloadDigest::hash(&slice) != entry.digest {
    return Err(Error::DigestMismatch);
  }
  Ok(slice)
}

/// Super-slab consolidating many small files (`<= 32 KiB`) into a single
/// 256 KiB..=512 KiB batch for whole-batch `autozstd` compression.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackBatch {
  pub version: u8,
  pub entry_li: Vec<PackBatchEntry>,
  pub body: Bytes,
}

impl PackBatch {
  /// Exact encoded byte size of this batch.
  #[must_use]
  pub fn encoded_len(&self) -> usize {
    let meta_len: usize = self.entry_li.iter().map(PackBatchEntry::encoded_len).sum();
    1 + varint::encoded_len(self.entry_li.len() as u64)
      + meta_len
      + varint::encoded_len(self.body.len() as u64)
      + self.body.len()
  }

  /// Serializes the batch into a single contiguous byte vector.
  #[must_use]
  pub fn to_bytes(&self) -> Vec<u8> {
    let mut buf = vec![0u8; self.encoded_len()];
    let mut w = Writer::new(&mut buf);
    let _ = self.encode(&mut w);
    let pos = w.position();
    buf.truncate(pos);
    buf
  }

  /// Parses a batch from raw uncompressed bytes.
  pub fn from_bytes(raw: &[u8]) -> Result<Self> {
    let mut r = Reader::new(raw);
    let batch = Self::decode(&mut r)?;
    if !r.is_empty() {
      return Err(Error::TrailingBytes);
    }
    if batch.version != PACK_BATCH_VERSION {
      return Err(Error::Version(u16::from(batch.version)));
    }
    Ok(batch)
  }

  /// Parses a batch from an owned buffer, slicing `body` zero-copy out of it.
  pub fn from_bytes_owned(raw: Bytes) -> Result<Self> {
    let mut r = Reader::new(&raw);
    let version = r.u8()?;
    if version != PACK_BATCH_VERSION {
      return Err(Error::Version(u16::from(version)));
    }
    let entry_li: Vec<PackBatchEntry> = decode_vec(&mut r)?;
    let body_len = usize::try_from(r.varint()?).map_err(|_| CodecError::Truncated)?;
    if r.remaining() < body_len {
      return Err(CodecError::Truncated.into());
    }
    if r.remaining() > body_len {
      return Err(Error::TrailingBytes);
    }
    let start = r.position();
    let body = raw.slice(start..start + body_len);
    Ok(Self {
      version,
      entry_li,
      body,
    })
  }

  /// Unpacks all entries, slicing `body` zero-copy and verifying each BLAKE3 digest.
  pub fn unpack(&self) -> Result<Vec<(PackBatchEntry, Bytes)>> {
    let mut out = Vec::with_capacity(self.entry_li.len());
    for entry in &self.entry_li {
      let slice = slice_and_verify_entry(&self.body, entry)?;
      out.push((entry.clone(), slice));
    }
    Ok(out)
  }

  /// Unpacks all entries by moving their metadata instead of cloning it.
  pub fn into_unpack(self) -> Result<Vec<(PackBatchEntry, Bytes)>> {
    let mut out = Vec::with_capacity(self.entry_li.len());
    for entry in self.entry_li {
      let slice = slice_and_verify_entry(&self.body, &entry)?;
      out.push((entry, slice));
    }
    Ok(out)
  }

  /// Encodes `item_li` into one batch buffer: one allocation, one copy per
  /// payload, and bytes identical to [`PackBatchBuilder`] + [`Self::to_bytes`].
  pub fn encode_item_li_owned(item_li: &[(String, u64, PayloadDigest, Bytes)]) -> Result<Vec<u8>> {
    let mut body_len = 0usize;
    let mut meta_len = 0usize;
    for (rel_path, _, _, data) in item_li {
      if data.len() > SMALL_FILE_MAX {
        return Err(Error::PackBatchOverflow);
      }
      u32::try_from(body_len).map_err(|_| Error::PackBatchOverflow)?;
      body_len += data.len();
      meta_len += varint::encoded_len(rel_path.len() as u64) + rel_path.len() + ENTRY_TAIL_LEN;
    }

    let total_len = 1
      + varint::encoded_len(item_li.len() as u64)
      + meta_len
      + varint::encoded_len(body_len as u64)
      + body_len;
    let mut buf = vec![0u8; total_len];
    let mut w = Writer::new(&mut buf);
    w.u8(PACK_BATCH_VERSION)?;
    w.varint(item_li.len() as u64)?;
    let mut offset = 0usize;
    for (rel_path, mtime_ns, digest, data) in item_li {
      let len = u32::try_from(data.len()).map_err(|_| Error::PackBatchOverflow)?;
      let start = u32::try_from(offset).map_err(|_| Error::PackBatchOverflow)?;
      rel_path.encode(&mut w)?;
      w.u64_be(*mtime_ns)?;
      digest.encode(&mut w)?;
      w.u32_be(start)?;
      w.u32_be(len)?;
      offset += data.len();
    }
    w.varint(body_len as u64)?;
    for (_, _, _, data) in item_li {
      w.buf(data)?;
    }
    let pos = w.position();
    buf.truncate(pos);
    Ok(buf)
  }
}

impl Encode for PackBatch {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u8(self.version)?;
    encode_vec(&self.entry_li, w)?;
    encode_bytes(&self.body, w)
  }
}

impl<'de> Decode<'de> for PackBatch {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      version: r.u8()?,
      entry_li: decode_vec(r)?,
      body: decode_bytes(r)?,
    })
  }
}

/// Incremental builder that emits `PackBatch` super-slabs bounded to
/// [`PACK_BATCH_MAX`].
#[derive(Debug)]
pub struct PackBatchBuilder {
  entry_li: Vec<PackBatchEntry>,
  body: Vec<u8>,
  est_len: usize,
  max_batch_len: usize,
}

impl Default for PackBatchBuilder {
  fn default() -> Self {
    Self::new(PACK_BATCH_MAX)
  }
}

impl PackBatchBuilder {
  /// Creates a new builder targeting `max_batch_len` bytes (clamped to at least
  /// [`PACK_BATCH_TARGET`]).
  #[must_use]
  pub fn new(max_batch_len: usize) -> Self {
    let cap = max_batch_len.max(PACK_BATCH_TARGET);
    Self {
      entry_li: Vec::new(),
      body: Vec::with_capacity(cap),
      est_len: 16,
      max_batch_len: cap,
    }
  }

  /// Appends one small file (`<= 32 KiB`). If adding it would exceed the batch
  /// ceiling, returns the completed prior batch and starts a fresh batch with
  /// this file.
  pub fn push(
    &mut self,
    rel_path: String,
    mtime_ns: u64,
    digest: PayloadDigest,
    data: &[u8],
  ) -> Result<Option<PackBatch>> {
    if data.len() > SMALL_FILE_MAX {
      return Err(Error::PackBatchOverflow);
    }
    let item_overhead = 64 + rel_path.len() + data.len();
    let flushed = if !self.entry_li.is_empty() && self.est_len + item_overhead > self.max_batch_len
    {
      Some(self.take_batch())
    } else {
      None
    };

    let offset = u32::try_from(self.body.len()).map_err(|_| Error::PackBatchOverflow)?;
    let len = u32::try_from(data.len()).map_err(|_| Error::PackBatchOverflow)?;
    self.body.extend_from_slice(data);
    self.entry_li.push(PackBatchEntry {
      rel_path,
      mtime_ns,
      digest,
      offset,
      len,
    });
    self.est_len += item_overhead;
    Ok(flushed)
  }

  /// Finalizes any remaining buffered entries into a `PackBatch`.
  #[must_use]
  pub fn finish(self) -> Option<PackBatch> {
    if self.entry_li.is_empty() {
      None
    } else {
      Some(PackBatch {
        version: PACK_BATCH_VERSION,
        entry_li: self.entry_li,
        body: Bytes::from(self.body),
      })
    }
  }

  fn take_batch(&mut self) -> PackBatch {
    let entry_li = mem::take(&mut self.entry_li);
    let body = mem::replace(&mut self.body, Vec::with_capacity(self.max_batch_len));
    self.est_len = 16;
    PackBatch {
      version: PACK_BATCH_VERSION,
      entry_li,
      body: Bytes::from(body),
    }
  }
}

/// Zstd decoder policy matching `autozstd`: magicless single frames.
const BASE_ZSTD_CONFIG: DecoderConfig = DecoderConfig::DEFAULT
  .with_format(FrameFormat::Magicless)
  .with_frame_mode(FrameMode::Single);

thread_local! {
  static ZSTD_DEC: RefCell<Option<Decompressor>> = const { RefCell::new(None) };
}

/// Decompresses one magicless frame, bounding the output at `max_len` bytes.
fn decompress_zstd_limit(payload: &[u8], max_len: usize) -> Result<Vec<u8>> {
  let config =
    BASE_ZSTD_CONFIG.with_limits(DecodeLimits::DEFAULT.with_max_output_bytes(Some(max_len as u64)));
  let out = ZSTD_DEC.with_borrow_mut(|slot| {
    let dec = slot.get_or_insert_with(|| Decompressor::new(config));
    if *dec.config() != config {
      dec.reconfigure(config);
    }
    dec.decompress(payload).map_err(|err| match err {
      DecodeError::OutputLimitExceeded { .. } => Error::from(AutozstdError::OutputLimit(max_len)),
      other => Error::from(AutozstdError::Decode(other)),
    })
  })?;
  Ok(out)
}

/// Network-aware adaptive Zstd compressor wrapping `autozstd::Adaptive`.
#[derive(Clone, Debug)]
pub struct Compressor {
  adaptive: Adaptive,
  fixed_level: Option<Level>,
  disabled: bool,
}

impl Default for Compressor {
  fn default() -> Self {
    Self::new(None)
  }
}

impl Compressor {
  /// Creates a compressor (`None` uses live `autozstd::Adaptive`; `Some(lvl)`
  /// pins a fixed Zstd level while preserving raw fallback for incompressible
  /// data).
  #[must_use]
  pub const fn new(fixed_level: Option<Level>) -> Self {
    Self::with_policy(fixed_level, false)
  }

  /// Creates a compressor with an explicit `disabled` override (`Type::Raw`
  /// passthrough with zero Zstd work when `disabled` is `true`).
  #[must_use]
  pub const fn with_policy(fixed_level: Option<Level>, disabled: bool) -> Self {
    Self {
      adaptive: Adaptive::new(),
      fixed_level,
      disabled,
    }
  }

  /// Returns the current compression choice for `net_speed_bps`.
  #[must_use]
  pub fn choice(&self, net_speed_bps: u64) -> Choice {
    if self.disabled {
      return Choice::Off;
    }
    match self.fixed_level {
      Some(lvl) => Choice::Level(lvl),
      None => self.adaptive.choice(net_speed_bps),
    }
  }

  /// Encodes an owned buffer, keeping the allocation zero-copy when `Type::Raw`
  /// is chosen (disabled, incompressible `.tar.xz`, random bytes, or sub-threshold data).
  #[must_use]
  pub fn encode_owned(&mut self, data: Vec<u8>, net_speed_bps: u64) -> (Type, Vec<u8>) {
    if self.disabled {
      return (Type::Raw, data);
    }
    let encoded = match self.fixed_level {
      Some(lvl) => encode_owned(data, lvl),
      None => self.adaptive.encode_owned(data, net_speed_bps),
    };
    encoded.into_parts()
  }

  /// Encodes an owned buffer, clamping adaptive selection to `Level::Fastest`
  /// when `fast_only` is true (never turning compressible payloads into `Type::Raw`
  /// unless `Adaptive` itself rejects compression).
  #[must_use]
  pub fn encode_owned_bounded(
    &mut self,
    data: Vec<u8>,
    net_speed_bps: u64,
    fast_only: bool,
  ) -> (Type, Vec<u8>) {
    if self.disabled {
      return (Type::Raw, data);
    }
    if let Some(lvl) = self.fixed_level {
      return encode_owned(data, lvl).into_parts();
    }
    if fast_only {
      if matches!(self.adaptive.choice(net_speed_bps), Choice::Off) {
        return (Type::Raw, data);
      }
      let raw_len = data.len();
      let start = (raw_len >= MIN_OBSERVE_LEN).then(Instant::now);
      let (kind, out) = encode_owned(data, Level::Fastest).into_parts();
      if kind == Type::Zstd
        && let Some(t0) = start
      {
        let sec = t0.elapsed().as_secs_f64();
        if sec > 0.0 {
          self.adaptive.observe(
            Level::Fastest,
            raw_len as f64 / sec,
            (out.len() + 1) as f64 / (raw_len + 1) as f64,
          );
        }
      }
      return (kind, out);
    }
    self.adaptive.encode_owned(data, net_speed_bps).into_parts()
  }

  /// Encodes `data` into a `[Type | payload]` envelope.
  #[must_use]
  pub fn encode_envelope(&mut self, data: &[u8], net_speed_bps: u64) -> Vec<u8> {
    if self.disabled {
      let mut out = Vec::with_capacity(1 + data.len());
      out.push(Type::Raw as u8);
      out.extend_from_slice(data);
      return out;
    }
    match self.fixed_level {
      Some(lvl) => encode_envelope(data, lvl),
      None => self.adaptive.encode(data, net_speed_bps),
    }
  }

  /// Decodes a `(type_tag, payload)` pair with a strict output size ceiling,
  /// preserving `Type::Raw` zero-copy and decompressing `Type::Zstd` directly
  /// without copying into an intermediate envelope buffer.
  pub fn decode_payload(comp_type: u8, payload: Bytes, max_len: usize) -> Result<Bytes> {
    match Type::try_from(comp_type)? {
      Type::Raw => {
        if payload.len() > max_len {
          return Err(AutozstdError::OutputLimit(max_len).into());
        }
        Ok(payload)
      }
      Type::Zstd => Ok(Bytes::from(decompress_zstd_limit(&payload, max_len)?)),
    }
  }

  /// Decodes a `[Type | payload]` envelope with a strict output size ceiling.
  pub fn decode_envelope(envelope: &[u8], max_len: usize) -> Result<Vec<u8>> {
    Ok(decode_limit(envelope, max_len)?)
  }
}
