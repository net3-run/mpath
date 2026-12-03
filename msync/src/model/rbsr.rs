//! RBSR areas, slices, ranges and tree summaries.

use super::*;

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
