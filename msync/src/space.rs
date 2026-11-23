use std::{
  cmp::Ordering,
  fs,
  mem::size_of,
  path::{Path as FsPath, PathBuf},
};

use ihash::{HashMap, HashMapExt, HashSet};
use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Writer, varint};

use crate::{
  Error, Result,
  catalog::CatalogEntry,
  ignore::{PART_PREFIX, STATE_DIR},
  model::{Area, Entry, Path, PayloadDigest, PrivateInterest, SubspaceId, Timestamp},
  proto::ConflictPolicy,
};

const BASELINE_MAGIC: [u8; 4] = *b"MPSB";
const BASELINE_VERSION: u8 = 1;
/// Fixed leading bytes: magic plus one-byte version.
const BASELINE_PREFIX_LEN: usize = BASELINE_MAGIC.len() + 1;
const BASELINE_FILE_NAME: &str = "baseline.bin";

/// Three-dimensional sync scope pairing Willow [`Area`] with [`PrivateInterest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncScope {
  pub area: Area,
  pub interest: PrivateInterest,
}

impl SyncScope {
  /// Full scope across all subspaces, paths, and timestamps.
  #[must_use]
  pub fn full() -> Self {
    Self {
      area: Area::full(),
      interest: PrivateInterest::new(None, Path::root()),
    }
  }

  /// Scope restricted to `path_prefix` (and optional `subspace`).
  #[must_use]
  pub fn for_prefix(path_prefix: Path, subspace: Option<SubspaceId>) -> Self {
    let (sub_start, sub_end) = match subspace {
      Some(id) => (id, id),
      None => (SubspaceId::MIN, SubspaceId::MAX),
    };
    let area = Area {
      subspace_start: sub_start,
      subspace_end: sub_end,
      path_prefix: path_prefix.clone(),
      time_start: Timestamp::ZERO,
      time_end: Timestamp::MAX,
    };
    Self {
      area,
      interest: PrivateInterest::new(subspace, path_prefix),
    }
  }

  /// True when `path` lies inside this scope's prefix.
  #[must_use]
  pub fn includes_path(&self, path: &Path) -> bool {
    self.area.path_prefix.is_prefix_of(path)
  }

  /// True when `entry` satisfies all 3D area bounds and interest filter.
  #[must_use]
  pub fn includes_entry(&self, entry: &Entry) -> bool {
    self.area.contains_entry(entry) && self.interest.includes_entry(entry)
  }
}

/// Last-synced digest baseline persisted under `<root>/.msync/baseline.bin`
/// so true concurrent edits can be distinguished from clean fast-forwards.
#[derive(Clone, Debug, Default)]
pub struct BaselineMap {
  digest_map: HashMap<String, PayloadDigest>,
}

impl BaselineMap {
  /// Creates an empty baseline map.
  #[must_use]
  pub fn new() -> Self {
    Self {
      digest_map: HashMap::new(),
    }
  }

  /// Canonical file path inside `<root>/.msync/`.
  #[must_use]
  pub fn file_path(root: &FsPath) -> PathBuf {
    root.join(STATE_DIR).join(BASELINE_FILE_NAME)
  }

  /// Returns the baseline digest for `rel_path`, if any.
  #[must_use]
  pub fn get(&self, rel_path: &str) -> Option<PayloadDigest> {
    self.digest_map.get(rel_path).copied()
  }

  /// Records a converged digest for `rel_path`.
  pub fn set(&mut self, rel_path: String, digest: PayloadDigest) {
    self.digest_map.insert(rel_path, digest);
  }

  /// Removes a deleted path from the baseline map.
  pub fn remove(&mut self, rel_path: &str) {
    self.digest_map.remove(rel_path);
  }

  /// Iterates over all tracked relative paths in the baseline.
  pub fn path_li(&self) -> impl Iterator<Item = &str> {
    self.digest_map.keys().map(String::as_str)
  }

  /// Serializes the baseline map into compact binary format.
  #[must_use]
  pub fn to_bytes(&self) -> Vec<u8> {
    let mut cap = BASELINE_PREFIX_LEN + varint::encoded_len(self.digest_map.len() as u64);
    for path in self.digest_map.keys() {
      cap += varint::encoded_len(path.len() as u64) + path.len() + size_of::<PayloadDigest>();
    }
    let mut buf = vec![0u8; cap];
    let mut w = Writer::new(&mut buf);
    let _ = w.buf(&BASELINE_MAGIC);
    let _ = w.u8(BASELINE_VERSION);
    let _ = w.varint(self.digest_map.len() as u64);
    for (path, digest) in &self.digest_map {
      let _ = path.encode(&mut w);
      let _ = digest.encode(&mut w);
    }
    let pos = w.position();
    buf.truncate(pos);
    buf
  }

  /// Deserializes a baseline map from raw bytes.
  pub fn from_bytes(raw: &[u8]) -> Result<Self> {
    if raw.is_empty() {
      return Ok(Self::new());
    }
    let mut r = Reader::new(raw);
    let magic: [u8; 4] = r.array()?;
    if magic != BASELINE_MAGIC {
      return Err(Error::Protocol);
    }
    let version = r.u8()?;
    if version != BASELINE_VERSION {
      return Ok(Self::new());
    }
    let cnt = usize::try_from(r.varint()?).map_err(|_| CodecError::Truncated)?;
    let mut digest_map = HashMap::with_capacity(cnt.min(4096));
    for _ in 0..cnt {
      let path = String::decode(&mut r)?;
      let digest = PayloadDigest::decode(&mut r)?;
      digest_map.insert(path, digest);
    }
    Ok(Self { digest_map })
  }
}

/// Outcome of resolving a local entry against an incoming remote entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConflictOutcome {
  Equal,
  KeepLocal,
  TakeRemote,
  ConflictKeepBoth {
    conflict_rel_path: String,
    local_wins: bool,
  },
}

/// Canonical Willow LWW comparison: `(timestamp, subspace_id, payload_digest)`.
#[must_use]
pub fn compare_lww(left: &Entry, right: &Entry) -> Ordering {
  left
    .timestamp
    .cmp(&right.timestamp)
    .then_with(|| left.subspace.cmp(&right.subspace))
    .then_with(|| left.payload_digest.cmp(&right.payload_digest))
}

/// Resolves a local entry against a remote entry under `policy` and `baseline`.
#[must_use]
pub fn resolve_entry(
  local: Option<&CatalogEntry>,
  remote: &CatalogEntry,
  baseline: Option<PayloadDigest>,
  policy: ConflictPolicy,
) -> ConflictOutcome {
  let Some(loc) = local else {
    if remote.tombstone {
      return ConflictOutcome::Equal;
    }
    return ConflictOutcome::TakeRemote;
  };

  if loc.tombstone == remote.tombstone
    && (loc.tombstone || loc.lengthy.entry.payload_digest == remote.lengthy.entry.payload_digest)
  {
    return ConflictOutcome::Equal;
  }

  let ord = compare_lww(&loc.lengthy.entry, &remote.lengthy.entry);
  if policy == ConflictPolicy::Newest || loc.tombstone || remote.tombstone {
    return if ord == Ordering::Greater {
      ConflictOutcome::KeepLocal
    } else {
      ConflictOutcome::TakeRemote
    };
  }

  let local_digest = loc.lengthy.entry.payload_digest;
  let remote_digest = remote.lengthy.entry.payload_digest;
  if baseline == Some(local_digest) {
    return ConflictOutcome::TakeRemote;
  }
  if baseline == Some(remote_digest) {
    return ConflictOutcome::KeepLocal;
  }

  let local_wins = ord == Ordering::Greater;
  let (loser_ts, loser_sub) = if local_wins {
    (
      remote.lengthy.entry.timestamp.as_u64(),
      remote.lengthy.entry.subspace,
    )
  } else {
    (
      loc.lengthy.entry.timestamp.as_u64(),
      loc.lengthy.entry.subspace,
    )
  };
  let rel = willow_to_rel_path(&loc.lengthy.entry.path);
  let conflict_rel_path = make_conflict_rel_path(&rel, loser_ts, loser_sub);
  ConflictOutcome::ConflictKeepBoth {
    conflict_rel_path,
    local_wins,
  }
}

/// Formats `<name>.sync-conflict-<ts>-<node>` safely within `PathComponent` bounds.
#[must_use]
pub fn make_conflict_rel_path(rel_path: &str, ts_ns: u64, subspace: SubspaceId) -> String {
  let b = subspace.as_bytes();
  let node_hex = format!("{:02x}{:02x}{:02x}{:02x}", b[0], b[1], b[2], b[3]);
  format!("{rel_path}.sync-conflict-{ts_ns}-{node_hex}")
}

/// Converts a Willow [`Path`] (`/a/b/c`) into a relative path string (`a/b/c`).
#[must_use]
pub fn willow_to_rel_path(path: &Path) -> String {
  let mut out = String::with_capacity(path.text_len());
  for comp in path.component_li() {
    if !out.is_empty() {
      out.push('/');
    }
    out.push_str(comp.as_str());
  }
  out
}

/// Safely resolves a relative path inside `root`, rejecting traversal or symlink escapes.
pub fn rel_to_fs_path(root: &FsPath, rel: &str) -> Result<PathBuf> {
  if rel.is_empty() || rel.starts_with('/') || rel.contains('\0') {
    return Err(Error::PathEscape);
  }
  let mut out = root.to_path_buf();
  for seg in rel.split('/') {
    if seg.is_empty() || seg == "." || seg == ".." || seg.contains('\\') {
      return Err(Error::PathEscape);
    }
    out.push(seg);
    if let Ok(meta) = fs::symlink_metadata(&out)
      && meta.file_type().is_symlink()
    {
      return Err(Error::PathEscape);
    }
  }
  Ok(out)
}

/// Resolves a relative path inside `root` while caching already-verified
/// symlink-free parent directories in `verified_dir_set`.
pub fn rel_to_fs_path_cached(
  root: &FsPath,
  rel: &str,
  verified_dir_set: &mut HashSet<PathBuf>,
) -> Result<PathBuf> {
  if rel.is_empty() || rel.starts_with('/') || rel.contains('\0') {
    return Err(Error::PathEscape);
  }
  let mut out = root.to_path_buf();
  let mut iter = rel.split('/').peekable();
  while let Some(seg) = iter.next() {
    if seg.is_empty() || seg == "." || seg == ".." || seg.contains('\\') {
      return Err(Error::PathEscape);
    }
    out.push(seg);
    let is_parent = iter.peek().is_some();
    if is_parent && verified_dir_set.contains(&out) {
      continue;
    }
    if let Ok(meta) = fs::symlink_metadata(&out) {
      if meta.file_type().is_symlink() {
        return Err(Error::PathEscape);
      }
      if is_parent && meta.file_type().is_dir() {
        verified_dir_set.insert(out.clone());
      }
    }
  }
  Ok(out)
}

/// Generates a same-directory staging temporary path `.msync.part.<nonce>.<name>`.
pub fn make_part_path(root: &FsPath, rel: &str, nonce: u64) -> Result<PathBuf> {
  let target = rel_to_fs_path(root, rel)?;
  let file_name = target
    .file_name()
    .and_then(|n| n.to_str())
    .ok_or(Error::PathEscape)?;
  let parent = target.parent().unwrap_or(root);
  Ok(parent.join(format!("{PART_PREFIX}{nonce:016x}.{file_name}")))
}
