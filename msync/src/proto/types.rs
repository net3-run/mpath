use bytes::Bytes;
use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer};

use crate::model::{
  LengthyEntry, Path, SubspaceId, Timestamp, decode_bytes, decode_vec, encode_bytes, encode_vec,
};

/// Replication direction requested by a sync peer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SyncMode {
  Push = 0,
  Pull = 1,
  #[default]
  Bidi = 2,
  Subscribe = 3,
}

impl SyncMode {
  #[must_use]
  pub const fn from_u8(val: u8) -> Option<Self> {
    match val {
      0 => Some(Self::Push),
      1 => Some(Self::Pull),
      2 => Some(Self::Bidi),
      3 => Some(Self::Subscribe),
      _ => None,
    }
  }
}

impl Encode for SyncMode {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u8(*self as u8)
  }
}

impl<'de> Decode<'de> for SyncMode {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Self::from_u8(r.u8()?).ok_or(CodecError::Enum)
  }
}

/// Resolution policy when both peers modify the same path concurrently.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ConflictPolicy {
  #[default]
  Newest = 0,
  KeepBoth = 1,
}

impl ConflictPolicy {
  #[must_use]
  pub const fn from_u8(val: u8) -> Option<Self> {
    match val {
      0 => Some(Self::Newest),
      1 => Some(Self::KeepBoth),
      _ => None,
    }
  }
}

impl Encode for ConflictPolicy {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u8(*self as u8)
  }
}

impl<'de> Decode<'de> for ConflictPolicy {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Self::from_u8(r.u8()?).ok_or(CodecError::Enum)
  }
}

/// Subscription auto-sync path rule selector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SyncRuleKind {
  #[default]
  MetadataOnly = 0,
  Prefix = 1,
  Exact = 2,
  All = 3,
}

impl SyncRuleKind {
  #[must_use]
  pub const fn from_u8(val: u8) -> Option<Self> {
    match val {
      0 => Some(Self::MetadataOnly),
      1 => Some(Self::Prefix),
      2 => Some(Self::Exact),
      3 => Some(Self::All),
      _ => None,
    }
  }
}

impl Encode for SyncRuleKind {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u8(*self as u8)
  }
}

impl<'de> Decode<'de> for SyncRuleKind {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Self::from_u8(r.u8()?).ok_or(CodecError::Enum)
  }
}

/// Path matching rule driving background `StreamClass::Smooth` sync.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SyncPathRule {
  pub kind: SyncRuleKind,
  pub path: Path,
}

impl SyncPathRule {
  #[must_use]
  pub const fn new(kind: SyncRuleKind, path: Path) -> Self {
    Self { kind, path }
  }

  /// True when `target` should be downloaded automatically in background.
  #[must_use]
  pub fn matches(&self, target: &Path) -> bool {
    match self.kind {
      SyncRuleKind::MetadataOnly => false,
      SyncRuleKind::Prefix => self.path.is_prefix_of(target),
      SyncRuleKind::Exact => &self.path == target,
      SyncRuleKind::All => true,
    }
  }
}

impl Encode for SyncPathRule {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    self.kind.encode(w)?;
    self.path.encode(w)
  }
}

impl<'de> Decode<'de> for SyncPathRule {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      kind: SyncRuleKind::decode(r)?,
      path: Path::decode(r)?,
    })
  }
}

/// Compact catalog entry metadata exchanged inside `ManifestBatch` and `NotifyDelta`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncEntryMeta {
  pub file_id: u32,
  pub chunk_avg_len: u32,
  pub lengthy: LengthyEntry,
  pub tombstone: bool,
}

impl Encode for SyncEntryMeta {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u32_be(self.file_id)?;
    w.u32_be(self.chunk_avg_len)?;
    self.lengthy.encode(w)?;
    w.bool(self.tombstone)
  }
}

impl<'de> Decode<'de> for SyncEntryMeta {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      file_id: r.u32_be()?,
      chunk_avg_len: r.u32_be()?,
      lengthy: LengthyEntry::decode(r)?,
      tombstone: r.bool()?,
    })
  }
}

/// Explicit deletion marker propagated across peers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TombstoneMeta {
  pub subspace: SubspaceId,
  pub path: Path,
  pub timestamp: Timestamp,
}

impl Encode for TombstoneMeta {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    self.subspace.encode(w)?;
    self.path.encode(w)?;
    self.timestamp.encode(w)
  }
}

impl<'de> Decode<'de> for TombstoneMeta {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      subspace: SubspaceId::decode(r)?,
      path: Path::decode(r)?,
      timestamp: Timestamp::decode(r)?,
    })
  }
}

/// Compact chunk selection sent inside [`crate::proto::SyncFrame::ChunkNeed`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChunkSelection {
  Bitmask { total_chunk_cnt: u32, mask: Bytes },
  IndexList(Vec<u32>),
  FullFile,
}

const MAX_BITMASK_CHUNK_CNT: u32 = 16_777_216;

impl ChunkSelection {
  /// Returns `true` when requesting the full file without a signature exchange.
  #[must_use]
  pub const fn is_full_file(&self) -> bool {
    matches!(self, Self::FullFile)
  }

  /// Picks the smaller encoding (bitmask vs sparse index list) for `missing_li`.
  #[must_use]
  pub fn from_missing(missing_li: &[u32], total_chunk_cnt: u32) -> Self {
    let byte_len = (total_chunk_cnt as usize).div_ceil(8);
    if missing_li.len() * 4 > byte_len && total_chunk_cnt > 0 {
      let mut mask = vec![0u8; byte_len];
      for &idx in missing_li {
        let i = idx as usize;
        if i / 8 < mask.len() {
          mask[i / 8] |= 1u8 << (i % 8);
        }
      }
      Self::Bitmask {
        total_chunk_cnt,
        mask: Bytes::from(mask),
      }
    } else {
      Self::IndexList(missing_li.to_vec())
    }
  }

  /// Expands the selection back into ordered chunk indices.
  #[must_use]
  pub fn to_index_li(&self) -> Vec<u32> {
    match self {
      Self::Bitmask {
        total_chunk_cnt,
        mask,
      } => {
        let limit = (*total_chunk_cnt as usize).min(mask.len().saturating_mul(8));
        let mut out = Vec::new();
        for i in 0..limit {
          if (mask[i / 8] & (1u8 << (i % 8))) != 0 {
            out.push(u32::try_from(i).unwrap_or(u32::MAX));
          }
        }
        out
      }
      Self::IndexList(li) => li.clone(),
      Self::FullFile => Vec::new(),
    }
  }
}

impl Encode for ChunkSelection {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    match self {
      Self::Bitmask {
        total_chunk_cnt,
        mask,
      } => {
        w.u8(0)?;
        w.u32_be(*total_chunk_cnt)?;
        encode_bytes(mask, w)
      }
      Self::IndexList(li) => {
        w.u8(1)?;
        encode_vec(li, w)
      }
      Self::FullFile => w.u8(2),
    }
  }
}

impl<'de> Decode<'de> for ChunkSelection {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    match r.u8()? {
      0 => {
        let total_chunk_cnt = r.u32_be()?;
        if total_chunk_cnt > MAX_BITMASK_CHUNK_CNT {
          return Err(CodecError::Truncated);
        }
        let mask = decode_bytes(r)?;
        let expect_len = (total_chunk_cnt as usize).div_ceil(8);
        if mask.len() != expect_len {
          return Err(CodecError::Truncated);
        }
        Ok(Self::Bitmask {
          total_chunk_cnt,
          mask,
        })
      }
      1 => Ok(Self::IndexList(decode_vec(r)?)),
      2 => Ok(Self::FullFile),
      _ => Err(CodecError::Enum),
    }
  }
}
