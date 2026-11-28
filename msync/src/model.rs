use std::{
  cmp::Ordering,
  fmt,
  hash::{Hash, Hasher as StdHasher},
  iter::from_fn,
  ptr::eq as ptr_eq,
  str::{FromStr, from_utf8_unchecked},
};

use blake3::Hasher;
use bytes::Bytes;
use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, varint,
};

use crate::{Error, Result};

const DOMAIN_ENTRY_FP: &str = "mpath/sync-entry-fp/v1";
const MAX_COMPONENT_LEN: usize = 255;

/// Maximum number of path components.
pub const MAX_DEPTH: usize = 32;
/// Maximum canonical text length, including the leading slash.
pub const MAX_LEN: usize = 4096;

/// Encodes `data` (`Bytes` or slice) with a canonical varint length prefix.
pub(crate) fn encode_bytes(data: &[u8], w: &mut Writer<'_>) -> CodecResult<()> {
  data.encode(w)
}

/// Decodes length-prefixed bytes into owned `Bytes`.
pub(crate) fn decode_bytes(r: &mut Reader<'_>) -> CodecResult<Bytes> {
  Ok(Bytes::copy_from_slice(<&[u8]>::decode(r)?))
}

/// Encodes a slice of `Encode` items prefixed by its varint element count.
pub(crate) fn encode_vec<T: Encode>(li: &[T], w: &mut Writer<'_>) -> CodecResult<()> {
  w.varint(li.len() as u64)?;
  for item in li {
    item.encode(w)?;
  }
  Ok(())
}

/// Decodes a varint-length-prefixed `Vec<T>`.
pub(crate) fn decode_vec<'de, T: Decode<'de>>(r: &mut Reader<'de>) -> CodecResult<Vec<T>> {
  let len = usize::try_from(r.varint()?).map_err(|_| CodecError::Truncated)?;
  if len > r.remaining() {
    return Err(CodecError::Truncated);
  }
  let mut out = Vec::with_capacity(len.min(4096));
  for _ in 0..len {
    out.push(T::decode(r)?);
  }
  Ok(out)
}

/// Domain-separated keyed BLAKE3 streaming key/MAC deriver.
#[derive(Clone)]
pub struct KeyDeriver(Hasher);

impl KeyDeriver {
  #[must_use]
  pub fn new(domain: &str) -> Self {
    Self(Hasher::new_derive_key(domain))
  }

  pub fn update(&mut self, data: &[u8]) {
    self.0.update(data);
  }

  #[must_use]
  pub fn finalize(&self) -> [u8; 32] {
    *self.0.finalize().as_bytes()
  }
}

/// One-shot domain-separated key derivation using BLAKE3 `derive_key`.
#[must_use]
pub fn derive_key(domain: &str, material: &[u8]) -> [u8; 32] {
  let mut h = Hasher::new_derive_key(domain);
  h.update(material);
  *h.finalize().as_bytes()
}

/// Computes the plain BLAKE3 root digest of `data`.
#[must_use]
pub fn payload_root(data: &[u8]) -> PayloadDigest {
  PayloadDigest::from(*blake3::hash(data).as_bytes())
}

/// 32-byte node or workspace subspace identifier.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SubspaceId([u8; 32]);

impl SubspaceId {
  pub const MIN: Self = Self([0u8; 32]);
  pub const MAX: Self = Self([0xff; 32]);

  #[must_use]
  pub const fn from_bytes(bytes: [u8; 32]) -> Self {
    Self(bytes)
  }

  #[must_use]
  #[inline]
  pub const fn as_bytes(&self) -> &[u8; 32] {
    &self.0
  }

  #[must_use]
  #[inline]
  pub const fn encoded_len(self) -> usize {
    32
  }
}

impl fmt::Debug for SubspaceId {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "SubspaceId(")?;
    for b in &self.0[..4] {
      write!(f, "{b:02x}")?;
    }
    write!(f, "..)")
  }
}

impl Encode for SubspaceId {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.buf(&self.0)
  }
}

impl<'de> Decode<'de> for SubspaceId {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self(r.array()?))
  }
}

/// Monotonic entry version in nanoseconds (or any application-defined clock).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Timestamp(u64);

impl Timestamp {
  pub const ZERO: Self = Self(0);
  pub const MAX: Self = Self(u64::MAX);

  #[must_use]
  pub const fn new(value: u64) -> Self {
    Self(value)
  }

  #[must_use]
  #[inline]
  pub const fn as_u64(self) -> u64 {
    self.0
  }
}

impl Encode for Timestamp {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u64_be(self.0)
  }
}

impl<'de> Decode<'de> for Timestamp {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self(r.u64_be()?))
  }
}

/// BLAKE3 digest of an entry payload or content blob.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PayloadDigest([u8; 32]);

impl PayloadDigest {
  pub const ZERO: Self = Self([0u8; 32]);

  #[must_use]
  pub const fn from_bytes(bytes: [u8; 32]) -> Self {
    Self(bytes)
  }

  #[must_use]
  #[inline]
  pub const fn as_bytes(&self) -> &[u8; 32] {
    &self.0
  }

  #[must_use]
  #[inline]
  pub const fn to_digest(self) -> [u8; 32] {
    self.0
  }

  /// Plain BLAKE3 digest of a payload.
  #[must_use]
  pub fn hash(data: &[u8]) -> Self {
    Self(*blake3::hash(data).as_bytes())
  }
}

impl From<[u8; 32]> for PayloadDigest {
  fn from(bytes: [u8; 32]) -> Self {
    Self(bytes)
  }
}

impl From<PayloadDigest> for [u8; 32] {
  fn from(digest: PayloadDigest) -> Self {
    digest.0
  }
}

impl fmt::Display for PayloadDigest {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    for b in &self.0 {
      write!(f, "{b:02x}")?;
    }
    Ok(())
  }
}

impl fmt::Debug for PayloadDigest {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    fmt::Display::fmt(self, f)
  }
}

impl Encode for PayloadDigest {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.buf(&self.0)
  }
}

impl<'de> Decode<'de> for PayloadDigest {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self(r.array()?))
  }
}

#[inline]
fn is_valid_component(value: &str) -> bool {
  !value.is_empty()
    && value.len() <= MAX_COMPONENT_LEN
    && value != "."
    && value != ".."
    && !value.contains('/')
    && !value.contains('\0')
}

/// Canonical root-anchored flat UTF-8 path stored in a single `Bytes` buffer
/// without leading/trailing `/` (`""` denotes `/`).
///
/// Ordering is component-wise (`"a" < "a/z" < "a-b"`) rather than byte-wise so
/// directory prefix ranges remain contiguous inside [`crate::SyncCatalog`].
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Path {
  raw: Bytes,
}

impl Path {
  /// Builds the root path `/`.
  #[must_use]
  pub const fn root() -> Self {
    Self { raw: Bytes::new() }
  }

  /// Parses CLI/relative path syntax (`/` and `""` normalize to root).
  pub fn parse(value: &str) -> Result<Self> {
    if value.is_empty() || value == "/" {
      return Ok(Self::root());
    }
    let rest = value.strip_prefix('/').unwrap_or(value);
    if rest.is_empty() || rest.ends_with('/') {
      return Err(Error::PathComponent);
    }
    if 1usize.saturating_add(rest.len()) > MAX_LEN {
      return Err(Error::PathLen(MAX_LEN));
    }
    let mut depth = 0usize;
    for comp in rest.split('/') {
      if !is_valid_component(comp) {
        return Err(Error::PathComponent);
      }
      depth += 1;
      if depth > MAX_DEPTH {
        return Err(Error::PathDepth(MAX_DEPTH));
      }
    }
    Ok(Self {
      raw: Bytes::copy_from_slice(rest.as_bytes()),
    })
  }

  /// Relative UTF-8 path without leading slash (`""` for root `/`).
  #[must_use]
  #[inline]
  pub fn as_rel(&self) -> &str {
    // SAFETY: `Path::parse` and `Path::root` only store valid UTF-8.
    unsafe { from_utf8_unchecked(&self.raw) }
  }

  /// Iterates over path components without allocation.
  #[inline]
  pub fn component_iter(&self) -> impl Iterator<Item = &str> {
    let rel = self.as_rel();
    let mut split = if rel.is_empty() {
      None
    } else {
      Some(rel.split('/'))
    };
    from_fn(move || split.as_mut()?.next())
  }

  #[must_use]
  #[inline]
  pub fn depth(&self) -> usize {
    if self.raw.is_empty() {
      0
    } else {
      1 + self.raw.iter().filter(|&&b| b == b'/').count()
    }
  }

  #[must_use]
  #[inline]
  pub const fn is_empty(&self) -> bool {
    self.raw.is_empty()
  }

  /// True when `self` is a prefix of `other` (including equality).
  #[must_use]
  #[inline]
  pub fn is_prefix_of(&self, other: &Self) -> bool {
    let a = self.raw.as_ref();
    let b = other.raw.as_ref();
    a.is_empty() || (b.starts_with(a) && (b.len() == a.len() || b[a.len()] == b'/'))
  }

  #[must_use]
  #[inline]
  pub fn text_len(&self) -> usize {
    if self.raw.is_empty() {
      1
    } else {
      1 + self.raw.len()
    }
  }

  #[must_use]
  #[inline]
  pub fn encoded_len(&self) -> usize {
    varint::encoded_len(self.raw.len() as u64) + self.raw.len()
  }
}

impl Hash for Path {
  #[inline]
  fn hash<H: StdHasher>(&self, state: &mut H) {
    self.raw.hash(state);
  }
}

impl PartialOrd for Path {
  #[inline]
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}

impl Ord for Path {
  #[inline]
  fn cmp(&self, other: &Self) -> Ordering {
    if self.raw.len() == other.raw.len() && ptr_eq(self.raw.as_ptr(), other.raw.as_ptr()) {
      return Ordering::Equal;
    }
    // Component-wise comparison in one byte scan: end-of-path sorts before any
    // byte and `/` sorts before every non-separator byte.
    let left = self.raw.as_ref();
    let right = other.raw.as_ref();
    let common = left.len().min(right.len());
    for idx in 0..common {
      let a = sep_rank(left[idx]);
      let b = sep_rank(right[idx]);
      match a.cmp(&b) {
        Ordering::Equal => {}
        ord => return ord,
      }
    }
    left.len().cmp(&right.len())
  }
}

/// Maps `/` to `1` so it sorts before every regular path byte; path end is `0`.
#[inline]
const fn sep_rank(byte: u8) -> u16 {
  if byte == b'/' { 1 } else { byte as u16 + 1 }
}

impl fmt::Debug for Path {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    write!(f, "Path({self})")
  }
}

impl fmt::Display for Path {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    if self.raw.is_empty() {
      return f.write_str("/");
    }
    write!(f, "/{}", self.as_rel())
  }
}

impl FromStr for Path {
  type Err = Error;

  fn from_str(s: &str) -> Result<Self> {
    Self::parse(s)
  }
}

impl Encode for Path {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    self.as_rel().encode(w)
  }
}

impl<'de> Decode<'de> for Path {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let raw = <&str>::decode(r)?;
    if raw.starts_with('/') {
      return Err(CodecError::Utf8);
    }
    Self::parse(raw).map_err(|_| CodecError::Utf8)
  }
}

/// Three-dimensional sync entry plus payload length and digest.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Entry {
  pub subspace: SubspaceId,
  pub path: Path,
  pub timestamp: Timestamp,
  pub payload_len: u64,
  pub payload_digest: PayloadDigest,
}

impl Entry {
  #[must_use]
  pub const fn new(
    subspace: SubspaceId,
    path: Path,
    timestamp: Timestamp,
    payload_len: u64,
    payload_digest: PayloadDigest,
  ) -> Self {
    Self {
      subspace,
      path,
      timestamp,
      payload_len,
      payload_digest,
    }
  }

  #[must_use]
  #[inline]
  pub fn fingerprint(&self) -> EntryFingerprint {
    EntryFingerprint::of(self)
  }
}

impl Encode for Entry {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    self.subspace.encode(w)?;
    self.path.encode(w)?;
    self.timestamp.encode(w)?;
    w.u64_be(self.payload_len)?;
    self.payload_digest.encode(w)
  }
}

impl<'de> Decode<'de> for Entry {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      subspace: SubspaceId::decode(r)?,
      path: Path::decode(r)?,
      timestamp: Timestamp::decode(r)?,
      payload_len: r.u64_be()?,
      payload_digest: PayloadDigest::decode(r)?,
    })
  }
}

/// Domain-separated 256-bit content fingerprint supporting commutative XOR folding.
///
/// Only `(path, payload_len, payload_digest)` participate: peer-local
/// `subspace` and wall-clock timestamps diverge by design and must never
/// perturb the RBSR summary of otherwise identical trees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct EntryFingerprint([u8; 32]);

impl EntryFingerprint {
  pub const ZERO: Self = Self([0u8; 32]);

  #[must_use]
  pub fn of(entry: &Entry) -> Self {
    Self::of_catalog(entry, false)
  }

  /// Derives a content fingerprint distinguishing tombstones from 0-byte live files.
  #[must_use]
  pub fn of_catalog(entry: &Entry, tombstone: bool) -> Self {
    let mut scratch = [0u8; varint::MAX_LEN];
    let mut deriver = KeyDeriver::new(DOMAIN_ENTRY_FP);
    let rel = entry.path.as_rel();
    let len_n = varint::encode(rel.len() as u64, &mut scratch).unwrap_or(0);
    deriver.update(&scratch[..len_n]);
    deriver.update(rel.as_bytes());
    deriver.update(&[u8::from(tombstone)]);
    deriver.update(&entry.payload_len.to_be_bytes());
    deriver.update(entry.payload_digest.as_bytes());
    Self(deriver.finalize())
  }

  #[must_use]
  #[inline]
  pub fn xor(self, other: Self) -> Self {
    let mut out = [0u8; 32];
    let (left_li, _) = self.0.as_chunks::<8>();
    let (right_li, _) = other.0.as_chunks::<8>();
    for (slot, (left, right)) in out
      .as_chunks_mut::<8>()
      .0
      .iter_mut()
      .zip(left_li.iter().zip(right_li))
    {
      *slot = (u64::from_ne_bytes(*left) ^ u64::from_ne_bytes(*right)).to_ne_bytes();
    }
    Self(out)
  }
}

impl Encode for EntryFingerprint {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.buf(&self.0)
  }
}

impl<'de> Decode<'de> for EntryFingerprint {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self(r.array()?))
  }
}

/// Entry plus locally available payload byte count.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LengthyEntry {
  pub entry: Entry,
  pub available: u64,
}

impl LengthyEntry {
  #[must_use]
  pub fn new(entry: Entry, available: u64) -> Self {
    Self {
      available: available.min(entry.payload_len),
      entry,
    }
  }

  #[must_use]
  #[inline]
  pub const fn is_complete(&self) -> bool {
    self.available >= self.entry.payload_len
  }

  #[inline]
  pub fn set_available(&mut self, available: u64) {
    self.available = available.min(self.entry.payload_len);
  }

  #[inline]
  pub fn dehydrate(&mut self) {
    self.available = 0;
  }
}

impl Encode for LengthyEntry {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    self.entry.encode(w)?;
    w.u64_be(self.available)
  }
}

impl<'de> Decode<'de> for LengthyEntry {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let entry = Entry::decode(r)?;
    let available = r.u64_be()?;
    Ok(Self::new(entry, available))
  }
}

/// Inclusive three-dimensional sync range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Area {
  pub subspace_start: SubspaceId,
  pub subspace_end: SubspaceId,
  pub path_prefix: Path,
  pub time_start: Timestamp,
  pub time_end: Timestamp,
}

impl Area {
  pub fn new(
    subspace_start: SubspaceId,
    subspace_end: SubspaceId,
    path_prefix: Path,
    time_start: Timestamp,
    time_end: Timestamp,
  ) -> Result<Self> {
    if subspace_start > subspace_end || time_start > time_end {
      return Err(Error::RangeOrder);
    }
    Ok(Self {
      subspace_start,
      subspace_end,
      path_prefix,
      time_start,
      time_end,
    })
  }

  #[must_use]
  pub fn full() -> Self {
    Self {
      subspace_start: SubspaceId::MIN,
      subspace_end: SubspaceId::MAX,
      path_prefix: Path::root(),
      time_start: Timestamp::ZERO,
      time_end: Timestamp::MAX,
    }
  }

  #[must_use]
  #[inline]
  pub fn contains_entry(&self, entry: &Entry) -> bool {
    self.subspace_start <= entry.subspace
      && entry.subspace <= self.subspace_end
      && self.path_prefix.is_prefix_of(&entry.path)
      && self.time_start <= entry.timestamp
      && entry.timestamp <= self.time_end
  }
}

/// Region of interest filtering subspace and path prefix.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PrivateInterest {
  pub subspace: Option<SubspaceId>,
  pub path_prefix: Path,
}

impl PrivateInterest {
  #[must_use]
  pub const fn new(subspace: Option<SubspaceId>, path_prefix: Path) -> Self {
    Self {
      subspace,
      path_prefix,
    }
  }
}

/// Reconciliation-order entry coordinate: `(timestamp, path, subspace)`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ReconciliationIndex {
  pub timestamp: Timestamp,
  pub path: Path,
  pub subspace: SubspaceId,
}

impl ReconciliationIndex {
  #[must_use]
  pub fn of_entry(entry: &Entry) -> Self {
    Self {
      timestamp: entry.timestamp,
      path: entry.path.clone(),
      subspace: entry.subspace,
    }
  }

  /// Compares `entry` against `self` in reconciliation order without cloning `Path`.
  #[must_use]
  #[inline]
  pub fn cmp_entry(&self, entry: &Entry) -> Ordering {
    entry
      .timestamp
      .cmp(&self.timestamp)
      .then_with(|| entry.path.cmp(&self.path))
      .then_with(|| entry.subspace.cmp(&self.subspace))
  }
}

impl PartialOrd for ReconciliationIndex {
  #[inline]
  fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
    Some(self.cmp(other))
  }
}

impl Ord for ReconciliationIndex {
  #[inline]
  fn cmp(&self, other: &Self) -> Ordering {
    self
      .timestamp
      .cmp(&other.timestamp)
      .then_with(|| self.path.cmp(&other.path))
      .then_with(|| self.subspace.cmp(&other.subspace))
  }
}

impl Encode for ReconciliationIndex {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    self.timestamp.encode(w)?;
    self.path.encode(w)?;
    self.subspace.encode(w)
  }
}

impl<'de> Decode<'de> for ReconciliationIndex {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      timestamp: Timestamp::decode(r)?,
      path: Path::decode(r)?,
      subspace: SubspaceId::decode(r)?,
    })
  }
}

/// Half-open reconciliation range `[start, end)`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ReconciliationRange {
  pub start: ReconciliationIndex,
  pub end: Option<ReconciliationIndex>,
}

impl ReconciliationRange {
  #[must_use]
  pub fn includes_entry(&self, entry: &Entry) -> bool {
    self.start.cmp_entry(entry) != Ordering::Less
      && self
        .end
        .as_ref()
        .is_none_or(|end| end.cmp_entry(entry) == Ordering::Less)
  }
}

impl Encode for ReconciliationRange {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    self.start.encode(w)?;
    match &self.end {
      None => w.u8(0),
      Some(end) => {
        w.u8(1)?;
        end.encode(w)
      }
    }
  }
}

impl<'de> Decode<'de> for ReconciliationRange {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let start = ReconciliationIndex::decode(r)?;
    let end = match r.u8()? {
      0 => None,
      1 => Some(ReconciliationIndex::decode(r)?),
      _ => return Err(CodecError::Enum),
    };
    Ok(Self { start, end })
  }
}

/// Fine-grained RBSR slice constrained by subspace, path prefix, and reconciliation range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaSlice {
  pub subspace: Option<SubspaceId>,
  pub path_prefix: Path,
  pub range: ReconciliationRange,
}

impl AreaSlice {
  #[must_use]
  pub fn from_area(area: &Area) -> Self {
    let subspace = if area.subspace_start == area.subspace_end {
      Some(area.subspace_start)
    } else {
      None
    };
    let start = ReconciliationIndex {
      timestamp: area.time_start,
      path: Path::root(),
      subspace: SubspaceId::MIN,
    };
    let end = area
      .time_end
      .as_u64()
      .checked_add(1)
      .map(|ts| ReconciliationIndex {
        timestamp: Timestamp::new(ts),
        path: Path::root(),
        subspace: SubspaceId::MIN,
      });
    Self {
      subspace,
      path_prefix: area.path_prefix.clone(),
      range: ReconciliationRange { start, end },
    }
  }

  #[must_use]
  pub fn includes_entry(&self, entry: &Entry) -> bool {
    let subspace_ok = match self.subspace {
      None => true,
      Some(sub) => entry.subspace == sub,
    };
    subspace_ok && self.path_prefix.is_prefix_of(&entry.path) && self.range.includes_entry(entry)
  }
}

impl Encode for AreaSlice {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    match self.subspace {
      None => w.u8(0)?,
      Some(subspace) => {
        w.u8(1)?;
        subspace.encode(w)?;
      }
    }
    self.path_prefix.encode(w)?;
    self.range.encode(w)
  }
}

impl<'de> Decode<'de> for AreaSlice {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let subspace = match r.u8()? {
      0 => None,
      1 => Some(SubspaceId::decode(r)?),
      _ => return Err(CodecError::Enum),
    };
    Ok(Self {
      subspace,
      path_prefix: Path::decode(r)?,
      range: ReconciliationRange::decode(r)?,
    })
  }
}

/// Count, byte total, and XOR fingerprint summarizing an entry slice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Summary {
  pub count: u64,
  pub size: u64,
  pub fingerprint: EntryFingerprint,
}

impl Summary {
  #[must_use]
  #[inline]
  pub const fn neutral() -> Self {
    Self {
      count: 0,
      size: 0,
      fingerprint: EntryFingerprint::ZERO,
    }
  }

  #[must_use]
  #[inline]
  pub fn of_entry(entry: &Entry) -> Self {
    Self {
      count: 1,
      size: entry.payload_len,
      fingerprint: entry.fingerprint(),
    }
  }

  #[inline]
  pub fn combine_in_place(&mut self, other: &Self) {
    self.count = self.count.saturating_add(other.count);
    self.size = self.size.saturating_add(other.size);
    self.fingerprint = self.fingerprint.xor(other.fingerprint);
  }
}

impl Encode for Summary {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    self.fingerprint.encode(w)?;
    w.u64_be(self.count)?;
    w.u64_be(self.size)
  }
}

impl<'de> Decode<'de> for Summary {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      fingerprint: EntryFingerprint::decode(r)?,
      count: r.u64_be()?,
      size: r.u64_be()?,
    })
  }
}
