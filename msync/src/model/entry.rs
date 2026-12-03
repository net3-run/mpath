//! Sync entry, fingerprint and lengthy-entry types.

use super::*;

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
