use std::{cell::RefCell, time::Instant};

use autozstd::{
  Adaptive, Choice, ContentBucket, DEFAULT_MAX_WINDOW_LOG, Error as AutozstdError, Level,
  NetSignal, Type, classify, decode_payload_limit,
};
use bytes::Bytes;
use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_vec,
  encode_vec, varint,
};
use mzstd::{
  CompressionParams, Compressor as MzCompressor, EncoderConfig, FrameFormat, Level as ZLevel,
};

use crate::{
  Error, Result,
  chunk::SMALL_FILE_MAX,
  model::{PayloadDigest, decode_bytes},
};

/// Maximum encoded size for a single `PackBatch` super-slab (512 KiB).
pub const PACK_BATCH_MAX: usize = 512 * 1024;
/// Maximum decompressed frame limit for safety (16 MiB).
pub const DECODE_LIMIT_MAX: usize = 16 * 1024 * 1024;
const PACK_BATCH_VERSION: u8 = 1;
/// Fixed entry tail: `mtime_ns` (8) + digest (32) + offset (4) + len (4).
const ENTRY_TAIL_LEN: usize = 8 + 32 + 4 + 4;
const MIN_TIMED_LEN: usize = 8 * 1024;

type PackItem = (String, u64, PayloadDigest, Bytes);
type CompressOut = ((Type, Vec<u8>), Option<CompressTelemetry>);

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
    let res = mpath_codec::encode_vec_uninit(self.encoded_len(), |w| self.encode(w));
    debug_assert!(res.is_ok(), "PackBatch::to_bytes exceeded encoded_len()");
    res.unwrap_or_default()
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

  /// Encodes `item_li` into one batch buffer: one allocation, one copy per payload.
  pub fn encode_item_li_owned(item_li: &[PackItem]) -> Result<Vec<u8>> {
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
    let buf = mpath_codec::encode_vec_uninit(total_len, |w| {
      w.u8(PACK_BATCH_VERSION)?;
      w.varint(item_li.len() as u64)?;
      let mut offset = 0usize;
      for (rel_path, mtime_ns, digest, data) in item_li {
        let len = u32::try_from(data.len()).map_err(|_| CodecError::BufferFull)?;
        let start = u32::try_from(offset).map_err(|_| CodecError::BufferFull)?;
        rel_path.encode(w)?;
        w.u64_be(*mtime_ns)?;
        digest.encode(w)?;
        w.u32_be(start)?;
        w.u32_be(len)?;
        offset += data.len();
      }
      w.varint(body_len as u64)?;
      for (_, _, _, data) in item_li {
        w.buf(data)?;
      }
      Ok(())
    })?;
    Ok(buf)
  }
}

impl Encode for PackBatch {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u8(self.version)?;
    encode_vec(w, &self.entry_li)?;
    self.body.encode(w)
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

/// Per-chunk timing/size sample sent back from stateless workers to Core 0 `Adaptive`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct CompressTelemetry {
  pub level: Level,
  pub bucket: ContentBucket,
  pub raw_len: usize,
  pub wire_len: usize,
  pub elapsed_ns: u64,
}

const MAGICLESS_CFG: EncoderConfig = EncoderConfig::new().with_format(FrameFormat::Magicless);
const SLACK: usize = 16;
const SCRATCH_RETAIN_MAX: usize = 4 * 1024 * 1024;
const WLOG_MIN: u32 = 10;
const WLOG_MAX: u32 = 27;

#[inline]
fn bucket_window_log(data_len: usize, max_window_log: u32) -> u32 {
  let bucket = if data_len <= 256 * 1024 {
    18
  } else if data_len <= 1024 * 1024 {
    20
  } else {
    21
  };
  bucket.min(max_window_log.clamp(WLOG_MIN, WLOG_MAX))
}

/// Reusable per-worker Zstd compressor and scratch buffer avoiding `autozstd`
/// double `classify()` calls, per-chunk `windowLog` churn, and `shrink_to_fit`.
pub(crate) struct WorkerCodec {
  enc: Option<MzCompressor>,
  scratch: Vec<u8>,
}

impl WorkerCodec {
  pub(crate) const fn new() -> Self {
    Self {
      enc: None,
      scratch: Vec::new(),
    }
  }

  pub(crate) fn compress_raw(
    &mut self,
    data: Vec<u8>,
    level: Level,
    max_window_log: u32,
  ) -> (Type, Vec<u8>) {
    if data.len() > isize::MAX as usize - SLACK - 1 {
      return (Type::Raw, data);
    }
    let Ok(zlevel) = ZLevel::try_from(level.get()) else {
      return (Type::Raw, data);
    };
    let wlog = bucket_window_log(data.len(), max_window_log);
    let cfg = MAGICLESS_CFG
      .with_level(zlevel)
      .with_params(CompressionParams::default().with_window_log(wlog));

    let compressor = match self.enc {
      Some(ref mut c) => {
        if *c.config() != cfg && c.reconfigure(cfg).is_err() {
          return (Type::Raw, data);
        }
        c
      }
      None => match MzCompressor::new(cfg) {
        Ok(c) => self.enc.insert(c),
        Err(_) => return (Type::Raw, data),
      },
    };

    let limit = data.len().saturating_add(SLACK);
    if self.scratch.len() < limit {
      self.scratch.resize(limit, 0);
    }
    let res = match compressor.compress_to_slice(&data, &mut self.scratch[..limit]) {
      Ok(written) if written < data.len() && written <= limit => {
        (Type::Zstd, self.scratch[..written].to_vec())
      }
      _ => (Type::Raw, data),
    };
    if self.scratch.len() > SCRATCH_RETAIN_MAX {
      self.scratch.truncate(SCRATCH_RETAIN_MAX);
      self.scratch.shrink_to(SCRATCH_RETAIN_MAX);
    }
    res
  }
}

thread_local! {
  static LOCAL_CODEC: RefCell<WorkerCodec> = const { RefCell::new(WorkerCodec::new()) };
}

/// Core 0 precomputed compression policy dispatched with each worker task.
#[derive(Clone, Copy, Debug)]
pub(crate) enum CompressPlan {
  Disabled,
  Fixed(Level),
  Adaptive {
    choice_li: [Choice; 3],
    max_window_log: u32,
  },
}

/// Stateless worker compression helper executing a Core 0 [`CompressPlan`]
/// with a single `classify()` pass and zero per-chunk Zstd re-allocation.
pub(crate) fn compress_owned_with_plan(
  data: Vec<u8>,
  plan: CompressPlan,
  codec: &mut WorkerCodec,
) -> CompressOut {
  match plan {
    CompressPlan::Disabled => ((Type::Raw, data), None),
    CompressPlan::Fixed(level) => {
      if classify(&data) == ContentBucket::Incompressible {
        return ((Type::Raw, data), None);
      }
      (
        codec.compress_raw(data, level, DEFAULT_MAX_WINDOW_LOG),
        None,
      )
    }
    CompressPlan::Adaptive {
      choice_li,
      max_window_log,
    } => {
      let raw_len = data.len();
      let bucket = classify(&data);
      let Some(bidx) = bucket.index() else {
        return ((Type::Raw, data), None);
      };
      let Choice::Level(level) = choice_li[bidx] else {
        return ((Type::Raw, data), None);
      };
      let start = (raw_len >= MIN_TIMED_LEN).then(Instant::now);
      let (kind, out) = codec.compress_raw(data, level, max_window_log);
      let telemetry = if kind == Type::Zstd
        && let Some(t0) = start
      {
        let ns = u64::try_from(t0.elapsed().as_nanos()).unwrap_or(u64::MAX);
        (ns > 0).then_some(CompressTelemetry {
          level,
          bucket,
          raw_len,
          wire_len: out.len() + 1,
          elapsed_ns: ns,
        })
      } else {
        None
      };
      ((kind, out), telemetry)
    }
  }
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
    self.plan(
      128 * 1024,
      ContentBucket::Medium,
      &NetSignal::pipeline(net_speed_bps, 1, 0),
    )
  }

  /// Plans compression choice for `data_len`, `bucket`, and explicit [`NetSignal`].
  #[must_use]
  pub fn plan(&self, data_len: usize, bucket: ContentBucket, sig: &NetSignal) -> Choice {
    if self.disabled {
      return Choice::Off;
    }
    match self.fixed_level {
      Some(lvl) => Choice::Level(lvl),
      None => self.adaptive.plan(data_len, bucket, sig),
    }
  }

  /// Encodes an owned buffer, keeping the allocation zero-copy when `Type::Raw`
  /// is chosen (disabled, incompressible `.tar.xz`, random bytes, or sub-threshold data).
  #[must_use]
  pub fn encode_owned(&mut self, data: Vec<u8>, net_speed_bps: u64) -> (Type, Vec<u8>) {
    self.encode_owned_signal(data, &NetSignal::pipeline(net_speed_bps, 1, 0))
  }

  /// Encodes an owned buffer with full [`NetSignal`] control, keeping `Type::Raw` zero-copy.
  #[must_use]
  pub fn encode_owned_signal(&mut self, data: Vec<u8>, sig: &NetSignal) -> (Type, Vec<u8>) {
    if self.disabled {
      return (Type::Raw, data);
    }
    if let Some(level) = self.fixed_level {
      if classify(&data) == ContentBucket::Incompressible {
        return (Type::Raw, data);
      }
      return LOCAL_CODEC
        .with_borrow_mut(|codec| codec.compress_raw(data, level, sig.max_window_log));
    }
    let choice_li = self.adaptive.plan_buckets(data.len(), sig);
    let (out, tel_opt) = LOCAL_CODEC.with_borrow_mut(|codec| {
      compress_owned_with_plan(
        data,
        CompressPlan::Adaptive {
          choice_li,
          max_window_log: sig.max_window_log,
        },
        codec,
      )
    });
    if let Some(tel) = tel_opt {
      self.adaptive.observe_bucket(
        tel.level,
        tel.bucket,
        tel.raw_len,
        tel.wire_len,
        tel.elapsed_ns,
      );
    }
    out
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
      Type::Zstd => Ok(Bytes::from(decode_payload_limit(
        Type::Zstd,
        &payload,
        max_len,
      )?)),
    }
  }
}
