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

/// Decodes length-prefixed bytes into owned `Bytes`.
pub(crate) fn decode_bytes(r: &mut Reader<'_>) -> CodecResult<Bytes> {
  Ok(Bytes::copy_from_slice(<&[u8]>::decode(r)?))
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

mod entry;
mod rbsr;

pub use entry::{Entry, EntryFingerprint, LengthyEntry};
pub use rbsr::{
  Area, AreaSlice, PrivateInterest, ReconciliationIndex, ReconciliationRange, Summary,
};
