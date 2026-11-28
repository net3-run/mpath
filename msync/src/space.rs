#[cfg(not(unix))]
use std::fs;
#[cfg(target_os = "linux")]
use std::os::fd::RawFd;
use std::{
  cell::RefCell,
  cmp::Ordering,
  mem::size_of,
  path::{Path as FsPath, PathBuf},
};
#[cfg(unix)]
use std::{io, mem::zeroed};

use ihash::{HashMap, HashMapExt, HashSet};
use mpath_codec::{Decode, Encode, Error as CodecError, Reader, varint};

use crate::{
  Error, Result,
  cache_store::{Wal, truncate_file, write_atomic},
  catalog::CatalogEntry,
  ignore::{PART_PREFIX, STATE_DIR},
  model::{Area, Entry, Path, PayloadDigest, PrivateInterest, SubspaceId, Timestamp},
  proto::ConflictPolicy,
  state::{STATE_TAIL_LEN, open_state, seal_state},
};

const BASELINE_MAGIC: [u8; 4] = *b"MPSB";
const BASELINE_VERSION: u8 = 1;
/// Fixed leading bytes: magic plus one-byte version.
const BASELINE_PREFIX_LEN: usize = BASELINE_MAGIC.len() + 1;
const BASELINE_FILE_NAME: &str = "baseline.bin";
/// Delta journal beside the checkpoint; same framing as the chunk cache.
const BASELINE_LOG_NAME: &str = "baseline.log";
/// Journal size that folds into an atomic checkpoint.
const BASELINE_COMPACT_BYTES: u64 = 4 * 1024 * 1024;
const BASELINE_OP_SET: u8 = 1;
const BASELINE_OP_REMOVE: u8 = 2;

/// Three-dimensional sync scope pairing Willow [`Area`] with [`PrivateInterest`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncScope {
  pub area: Area,
  pub interest: PrivateInterest,
}

impl SyncScope {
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
}

/// Last-synced digest baseline persisted under `<root>/.msync/baseline.bin`
/// so true concurrent edits can be distinguished from clean fast-forwards.
#[derive(Debug, Default)]
pub struct BaselineMap {
  digest_map: HashMap<String, PayloadDigest>,
  /// `Some(digest)` upserts, `None` removes, journaled on the next save.
  pending: RefCell<HashMap<String, Option<PayloadDigest>>>,
}

impl Clone for BaselineMap {
  fn clone(&self) -> Self {
    Self {
      digest_map: self.digest_map.clone(),
      pending: RefCell::new(self.pending.borrow().clone()),
    }
  }
}

impl BaselineMap {
  /// Creates an empty baseline map.
  #[must_use]
  pub fn new() -> Self {
    Self {
      digest_map: HashMap::new(),
      pending: RefCell::new(HashMap::new()),
    }
  }

  /// Canonical file path inside `<root>/.msync/`.
  #[must_use]
  pub fn file_path(root: &FsPath) -> PathBuf {
    root.join(STATE_DIR).join(BASELINE_FILE_NAME)
  }

  /// Delta journal path inside `<root>/.msync/`.
  #[must_use]
  pub fn journal_path(root: &FsPath) -> PathBuf {
    root.join(STATE_DIR).join(BASELINE_LOG_NAME)
  }

  /// Returns the baseline digest for `rel_path`, if any.
  #[must_use]
  pub fn get(&self, rel_path: &str) -> Option<PayloadDigest> {
    self.digest_map.get(rel_path).copied()
  }

  /// Records a converged digest for `rel_path`.
  pub fn set(&mut self, rel_path: String, digest: PayloadDigest) {
    if self.digest_map.get(&rel_path) == Some(&digest) {
      return;
    }
    self.digest_map.insert(rel_path.clone(), digest);
    self.pending.borrow_mut().insert(rel_path, Some(digest));
  }

  /// Removes a deleted path from the baseline map.
  pub fn remove(&mut self, rel_path: &str) {
    if self.digest_map.remove(rel_path).is_none() {
      return;
    }
    self.pending.borrow_mut().insert(rel_path.to_owned(), None);
  }

  /// Iterates over all tracked relative paths in the baseline.
  pub fn path_li(&self) -> impl Iterator<Item = &str> {
    self.digest_map.keys().map(String::as_str)
  }

  /// Serializes the baseline map into compact binary format with a trailing
  /// 16-byte `ihash128` integrity tail.
  #[must_use]
  pub fn to_bytes(&self) -> Vec<u8> {
    let mut cap =
      BASELINE_PREFIX_LEN + varint::encoded_len(self.digest_map.len() as u64) + STATE_TAIL_LEN;
    for path in self.digest_map.keys() {
      cap += varint::encoded_len(path.len() as u64) + path.len() + size_of::<PayloadDigest>();
    }
    let res = mpath_codec::encode_vec_uninit(cap, |w| {
      w.buf(&BASELINE_MAGIC)?;
      w.u8(BASELINE_VERSION)?;
      w.varint(self.digest_map.len() as u64)?;
      for (path, digest) in &self.digest_map {
        path.encode(w)?;
        digest.encode(w)?;
      }
      Ok(())
    });
    debug_assert!(res.is_ok(), "BaselineMap::to_bytes exceeded reserved cap");
    seal_state(res.unwrap_or_default())
  }

  /// Deserializes a baseline map, rejecting a truncated body or a bad
  /// integrity tail with [`Error::Protocol`].
  pub fn from_bytes(raw: &[u8]) -> Result<Self> {
    if raw.is_empty() {
      return Ok(Self::new());
    }
    let raw = open_state(raw)?;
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
    Ok(Self {
      digest_map,
      pending: RefCell::new(HashMap::new()),
    })
  }

  /// Replays the delta journal over the loaded checkpoint.
  ///
  /// Stops at the first torn or checksum-mismatched trailing record, then
  /// folds the durable prefix into a fresh atomic checkpoint so a later append
  /// cannot land behind a half-written frame.
  pub fn replay(&mut self, root: &FsPath) -> Result<()> {
    let wal = Wal::new(Self::journal_path(root));
    let replay = wal.replay()?;
    let mut clean = !replay.torn;
    for body in &replay.record_li {
      if !self.apply_record(body) {
        clean = false;
        break;
      }
    }
    if !clean || !replay.record_li.is_empty() {
      self.checkpoint(root)?;
    }
    Ok(())
  }

  /// Journals pending changes with one `fsync`; compacts when the log grows.
  pub fn save(&self, root: &FsPath) -> Result<()> {
    let pending = self.pending.borrow();
    if pending.is_empty() {
      return Ok(());
    }
    let body_li: Vec<Vec<u8>> = pending
      .iter()
      .map(|(path, digest)| encode_record(path, *digest))
      .collect();
    drop(pending);
    let mut wal = Wal::new(Self::journal_path(root));
    wal.append_batch(body_li.iter().map(Vec::as_slice))?;
    self.pending.borrow_mut().clear();
    if wal.file_len() > BASELINE_COMPACT_BYTES {
      self.checkpoint(root)?;
    }
    Ok(())
  }

  /// Atomically rewrites the checkpoint and truncates the delta journal.
  pub fn checkpoint(&self, root: &FsPath) -> Result<()> {
    write_atomic(&Self::file_path(root), &self.to_bytes())?;
    truncate_file(&Self::journal_path(root))?;
    self.pending.borrow_mut().clear();
    Ok(())
  }

  fn apply_record(&mut self, body: &[u8]) -> bool {
    let mut reader = Reader::new(body);
    let Ok(op) = reader.u8() else {
      return false;
    };
    match op {
      BASELINE_OP_SET => {
        let Ok(path) = String::decode(&mut reader) else {
          return false;
        };
        let Ok(digest) = PayloadDigest::decode(&mut reader) else {
          return false;
        };
        if !reader.is_empty() {
          return false;
        }
        self.digest_map.insert(path, digest);
        true
      }
      BASELINE_OP_REMOVE => {
        let Ok(path) = String::decode(&mut reader) else {
          return false;
        };
        if !reader.is_empty() {
          return false;
        }
        self.digest_map.remove(&path);
        true
      }
      _ => false,
    }
  }
}

fn encode_record(path: &str, digest: Option<PayloadDigest>) -> Vec<u8> {
  match digest {
    Some(digest) => {
      let cap =
        1 + varint::encoded_len(path.len() as u64) + path.len() + size_of::<PayloadDigest>();
      mpath_codec::encode_vec_uninit(cap, |w| {
        w.u8(BASELINE_OP_SET)?;
        path.encode(w)?;
        digest.encode(w)
      })
      .unwrap_or_default()
    }
    None => {
      let cap = 1 + varint::encoded_len(path.len() as u64) + path.len();
      mpath_codec::encode_vec_uninit(cap, |w| {
        w.u8(BASELINE_OP_REMOVE)?;
        path.encode(w)
      })
      .unwrap_or_default()
    }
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
  let rel = loc.lengthy.entry.path.as_rel();
  let conflict_rel_path = make_conflict_rel_path(rel, loser_ts, loser_sub);
  ConflictOutcome::ConflictKeepBoth {
    conflict_rel_path,
    local_wins,
  }
}

/// Formats `<name>.sync-conflict-<ts>-<node>` safely within component bounds.
#[must_use]
pub fn make_conflict_rel_path(rel_path: &str, ts_ns: u64, subspace: SubspaceId) -> String {
  let b = subspace.as_bytes();
  let node_hex = format!("{:02x}{:02x}{:02x}{:02x}", b[0], b[1], b[2], b[3]);
  format!("{rel_path}.sync-conflict-{ts_ns}-{node_hex}")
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
  }
  validate_beneath(root, rel)?;
  Ok(out)
}

/// Resolves a relative path inside `root` while caching already-verified
/// symlink-free parent directories in `verified_dir_set`.
pub fn rel_to_fs_path_cached(
  root: &FsPath,
  rel: &str,
  _verified_dir_set: &mut HashSet<PathBuf>,
) -> Result<PathBuf> {
  if rel.is_empty() || rel.starts_with('/') || rel.contains('\0') {
    return Err(Error::PathEscape);
  }
  let mut out = root.to_path_buf();
  for seg in rel.split('/') {
    if seg.is_empty() || seg == "." || seg == ".." || seg.contains('\\') {
      return Err(Error::PathEscape);
    }
    out.push(seg);
  }
  // Directory caches can go stale if a parent is swapped for a symlink
  // mid-session, so re-validate the live descriptor chain on every resolve.
  validate_beneath(root, rel)?;
  Ok(out)
}

/// Validates `rel` against `root` without following symlinks, preferring
/// Linux `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)` and falling back to
/// an `O_NOFOLLOW` `openat` component walk.
#[cfg(unix)]
fn validate_beneath(root: &FsPath, rel: &str) -> Result<()> {
  use std::{
    ffi::CString,
    os::{
      fd::{AsRawFd, FromRawFd, OwnedFd},
      unix::ffi::OsStrExt,
    },
  };

  let root_c = CString::new(root.as_os_str().as_bytes()).map_err(|_| Error::PathEscape)?;
  // SAFETY: `root_c` is a valid NUL-terminated path and the returned fd is owned.
  let raw = unsafe {
    libc::open(
      root_c.as_ptr(),
      libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
    )
  };
  if raw < 0 {
    return Err(io::Error::last_os_error().into());
  }
  // SAFETY: `raw` is a fresh, valid descriptor.
  let root_fd = unsafe { OwnedFd::from_raw_fd(raw) };

  #[cfg(target_os = "linux")]
  if let Some(verdict) = openat2_beneath(root_fd.as_raw_fd(), rel) {
    return verdict;
  }

  let mut dir_fd = root_fd;
  let seg_li: Vec<&str> = rel.split('/').collect();
  for (idx, seg) in seg_li.iter().enumerate() {
    let Ok(seg_c) = CString::new(seg.as_bytes()) else {
      return Err(Error::PathEscape);
    };
    let is_last = idx + 1 == seg_li.len();
    if is_last {
      // SAFETY: `libc::stat` is a plain C struct for which all-zero is valid.
      let mut st: libc::stat = unsafe { zeroed() };
      // SAFETY: `dir_fd` is live and `seg_c`/`st` are valid pointers.
      let ret = unsafe {
        libc::fstatat(
          dir_fd.as_raw_fd(),
          seg_c.as_ptr(),
          &raw mut st,
          libc::AT_SYMLINK_NOFOLLOW,
        )
      };
      if ret == 0 && (st.st_mode & libc::S_IFMT) == libc::S_IFLNK {
        return Err(Error::PathEscape);
      }
      return Ok(());
    }
    // SAFETY: `dir_fd` is live; the returned fd (when >= 0) is owned below.
    let next = unsafe {
      libc::openat(
        dir_fd.as_raw_fd(),
        seg_c.as_ptr(),
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
      )
    };
    if next < 0 {
      let err = io::Error::last_os_error();
      return match err.raw_os_error() {
        // Missing parent: the caller will create it beneath a validated fd.
        Some(libc::ENOENT) => Ok(()),
        Some(libc::ELOOP) | Some(libc::EXDEV) | Some(libc::ENOTDIR) => Err(Error::PathEscape),
        _ => Err(err.into()),
      };
    }
    // SAFETY: `next` is a fresh, valid descriptor replacing the previous chain.
    dir_fd = unsafe { OwnedFd::from_raw_fd(next) };
  }
  Ok(())
}

#[cfg(not(unix))]
fn validate_beneath(root: &FsPath, rel: &str) -> Result<()> {
  let target = root.join(rel);
  if let Ok(meta) = fs::symlink_metadata(&target)
    && meta.file_type().is_symlink()
  {
    return Err(Error::PathEscape);
  }
  Ok(())
}

#[cfg(target_os = "linux")]
fn openat2_beneath(dir_fd: RawFd, rel: &str) -> Option<Result<()>> {
  use std::{
    ffi::CString,
    os::fd::{FromRawFd, OwnedFd},
  };

  const RESOLVE_NO_MAGICLINKS: u64 = 0x02;
  const RESOLVE_NO_SYMLINKS: u64 = 0x04;
  const RESOLVE_BENEATH: u64 = 0x08;
  #[repr(C)]
  struct OpenHow {
    flags: u64,
    mode: u64,
    resolve: u64,
  }

  let rel_c = CString::new(rel.as_bytes()).ok()?;
  let how = OpenHow {
    flags: (libc::O_PATH | libc::O_CLOEXEC) as u64,
    mode: 0,
    resolve: RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_MAGICLINKS,
  };
  // SAFETY: `dir_fd` is live and all pointers/sizes match `openat2`'s ABI.
  let ret = unsafe {
    libc::syscall(
      libc::SYS_openat2,
      dir_fd,
      rel_c.as_ptr(),
      &raw const how,
      size_of::<OpenHow>(),
    )
  };
  if ret >= 0 {
    // SAFETY: `ret` is the freshly opened descriptor we own.
    drop(unsafe { OwnedFd::from_raw_fd(ret as libc::c_int) });
    return Some(Ok(()));
  }
  let err = io::Error::last_os_error();
  match err.raw_os_error() {
    // Missing tail or unsupported syscall: fall back to the openat walk.
    Some(libc::ENOENT) | Some(libc::ENOSYS) | Some(libc::EINVAL) | Some(libc::E2BIG) => None,
    Some(libc::ELOOP) | Some(libc::EXDEV) | Some(libc::ENOTDIR) => Some(Err(Error::PathEscape)),
    _ => None,
  }
}

/// Generates the staging path for an already validated `target`.
pub(crate) fn part_path_for_target(target: &FsPath, nonce: u64) -> Result<PathBuf> {
  let file_name = target
    .file_name()
    .and_then(|n| n.to_str())
    .ok_or(Error::PathEscape)?;
  let parent = target.parent().ok_or(Error::PathEscape)?;
  Ok(parent.join(format!("{PART_PREFIX}{nonce:016x}.{file_name}")))
}
