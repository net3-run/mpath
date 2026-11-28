//! Crash-consistent chunk-state store: an append-only write-ahead journal plus
//! content-addressed per-file chunk blobs loaded on demand.
//!
//! Every mutation is a small self-checksummed journal record written with
//! `fsync`; replaying the journal is idempotent because each record fully
//! replaces (or removes) one path key. A half-written trailing record is
//! rejected by its `ihash128` tail, so recovery stops at the last durable
//! record. Checkpointing rewrites the compact index and truncates the journal.
//!
//! Chunk lists live in `chunks/<shard>/<key>.cnk`, so opening a large tree only
//! reads the flat index; per-file lists are hydrated on demand through a
//! bounded LRU. Blobs are keyed by the BLAKE3 digest of their encoded body,
//! which makes a replaced file's old blob unreferenced and thus collectable.

use std::{
  fs::{self, File, OpenOptions},
  io::{self, ErrorKind, Write as _},
  path::{Path as FsPath, PathBuf},
  process,
  rc::Rc,
};

use ihash::{HashMap, HashMapExt, HashSet, hash128};
use mpath_codec::{Decode, Encode, Reader, varint};

use crate::{
  Error, Result,
  chunk::ChunkMeta,
  state::{open_state, seal_state},
};

/// Flushes chunk-blob data without a hardware barrier.
///
/// Blob ordering only needs the bytes written before the referencing journal
/// record: a lost blob degrades to a cache miss and is GC'd, never to wrong
/// metadata, so macOS keeps a plain `fsync` here instead of a costly
/// `F_FULLFSYNC`.
#[cfg(target_os = "macos")]
fn sync_file_data(file: &File) -> io::Result<()> {
  use std::os::fd::AsRawFd;

  // SAFETY: `file` owns a live descriptor for the duration of the call.
  if unsafe { libc::fsync(file.as_raw_fd()) } == 0 {
    Ok(())
  } else {
    Err(io::Error::last_os_error())
  }
}

#[cfg(not(target_os = "macos"))]
fn sync_file_data(file: &File) -> io::Result<()> {
  file.sync_data()
}

/// Pushes data and the drive write cache to stable storage.
///
/// macOS `fsync` only hands bytes to the drive cache, so a power loss can still
/// drop a journal record that already returned success. `F_FULLFSYNC` orders
/// the flush; volumes that reject it degrade to `fsync` instead of failing the
/// save. This is the only `unsafe` block in the state layer.
#[cfg(target_os = "macos")]
fn full_fsync(file: &File) -> io::Result<()> {
  use std::os::fd::AsRawFd;

  let fd = file.as_raw_fd();
  // SAFETY: `fd` is owned by `file` and stays open for the call.
  if unsafe { libc::fcntl(fd, libc::F_FULLFSYNC) } == 0 {
    return Ok(());
  }
  let err = io::Error::last_os_error();
  if !matches!(err.raw_os_error(), Some(libc::EINVAL | libc::ENOTSUP)) {
    return Err(err);
  }
  // SAFETY: same descriptor and lifetime as above.
  if unsafe { libc::fsync(fd) } == 0 {
    Ok(())
  } else {
    Err(io::Error::last_os_error())
  }
}

/// Barrier for journal records before an append is acknowledged.
#[cfg(target_os = "macos")]
fn sync_file_durable(file: &File) -> io::Result<()> {
  full_fsync(file)
}

#[cfg(not(target_os = "macos"))]
fn sync_file_durable(file: &File) -> io::Result<()> {
  file.sync_data()
}

/// Barrier for checkpoint/index files, including their metadata.
#[cfg(target_os = "macos")]
fn sync_file_all_durable(file: &File) -> io::Result<()> {
  full_fsync(file)
}

#[cfg(not(target_os = "macos"))]
fn sync_file_all_durable(file: &File) -> io::Result<()> {
  file.sync_all()
}

/// Journal file name inside `<root>/.msync/`.
pub const JOURNAL_FILE_NAME: &str = "chunk_cache.log";
/// Content-addressed chunk blob directory inside `<root>/.msync/`.
pub const CHUNK_BLOB_DIR: &str = "chunks";
/// Default bound on chunk lists kept resident by the lazy loader.
pub const DEFAULT_BLOB_LRU_CAP: usize = 64;
/// Journal size that triggers an opportunistic checkpoint during a session.
pub const JOURNAL_COMPACT_BYTES: u64 = 4 * 1024 * 1024;

/// Wire size of one [`ChunkMeta`] (`u32` length plus a 16-byte digest).
const CHUNK_META_WIRE_LEN: usize = 20;
/// Hard cap on a single journal record body (paths and chunk state are small).
const MAX_RECORD_LEN: usize = 1 << 20;
/// Journal frame: 4-byte big-endian length plus a 16-byte `ihash128` tail.
const RECORD_TAIL_LEN: usize = 16;
const BLOB_MAGIC: [u8; 4] = *b"MPCK";
const BLOB_VERSION: u8 = 1;

/// Result of a chunk blob sweep.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GcStats {
  /// Blob files examined under the chunk directory.
  pub scanned_cnt: usize,
  /// Distinct chunk keys still referenced by the index.
  pub referenced_cnt: usize,
  /// Unreferenced blob (or leftover temp) files found.
  pub orphan_cnt: usize,
  /// Files actually deleted (always `0` for a dry run).
  pub removed_cnt: usize,
  /// Bytes occupied by the orphan files.
  pub freed_bytes: u64,
  /// Whether the sweep only counted.
  pub dry_run: bool,
}

/// Journal replay outcome.
pub(crate) struct Replay {
  pub(crate) record_li: Vec<Vec<u8>>,
  /// Length of the longest prefix that decodes as intact records.
  pub(crate) good_len: u64,
  /// True when bytes past `good_len` could not be decoded (torn tail).
  pub(crate) torn: bool,
}

/// Append-only, `fsync`-per-record journal.
#[derive(Debug)]
pub(crate) struct Wal {
  path: PathBuf,
  file: Option<File>,
  bytes: u64,
}

impl Wal {
  pub(crate) fn new(path: PathBuf) -> Self {
    Self {
      path,
      file: None,
      bytes: 0,
    }
  }

  pub(crate) fn bytes(&self) -> u64 {
    self.bytes
  }

  /// Current journal length on disk (`0` when it does not exist yet).
  pub(crate) fn file_len(&self) -> u64 {
    fs::metadata(&self.path).map_or(0, |meta| meta.len())
  }

  /// Reads every intact record and reports where the durable prefix ends.
  pub(crate) fn replay(&self) -> Result<Replay> {
    let raw = match fs::read(&self.path) {
      Ok(raw) => raw,
      Err(err) if err.kind() == ErrorKind::NotFound => {
        return Ok(Replay {
          record_li: Vec::new(),
          good_len: 0,
          torn: false,
        });
      }
      Err(err) => return Err(err.into()),
    };
    let mut record_li = Vec::new();
    let mut off = 0usize;
    let mut torn = false;
    while off < raw.len() {
      if raw.len() - off < 4 {
        torn = true;
        break;
      }
      let body_len = u32::from_be_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]]);
      let body_len = usize::try_from(body_len).unwrap_or(MAX_RECORD_LEN + 1);
      if body_len == 0 || body_len > MAX_RECORD_LEN {
        torn = true;
        break;
      }
      let body_end = off + 4 + body_len;
      let frame_end = body_end + RECORD_TAIL_LEN;
      if frame_end > raw.len() {
        torn = true;
        break;
      }
      let body = &raw[off + 4..body_end];
      if raw[body_end..frame_end] != hash128(body).to_be_bytes() {
        torn = true;
        break;
      }
      record_li.push(body.to_vec());
      off = frame_end;
    }
    let torn = torn || off != raw.len();
    Ok(Replay {
      record_li,
      good_len: off as u64,
      torn,
    })
  }

  /// Appends one framed record without a barrier.
  ///
  /// The chunk cache journals one record per file, so a hardware barrier here
  /// would cost a drive flush per file. The bytes still reach the page cache
  /// (surviving a process crash); [`Self::append_batch`] and
  /// [`Self::truncate`]/checkpoint supply the durable barrier. Losing the tail
  /// to a power cut only costs a cache miss, never wrong metadata.
  pub(crate) fn append(&mut self, body: &[u8]) -> Result<()> {
    self.write_records([body], false)
  }

  /// Appends many framed records with a single data sync.
  ///
  /// Used by delta state saves so a session's changed entries reach disk in one
  /// barrier instead of one `fsync` per key.
  pub(crate) fn append_batch<'a>(
    &mut self,
    bodies: impl IntoIterator<Item = &'a [u8]>,
  ) -> Result<()> {
    self.write_records(bodies, true)
  }

  fn write_records<'a>(
    &mut self,
    bodies: impl IntoIterator<Item = &'a [u8]>,
    durable: bool,
  ) -> Result<()> {
    let mut wrote = false;
    for body in bodies {
      if body.is_empty() || body.len() > MAX_RECORD_LEN {
        return Err(Error::Protocol);
      }
      if self.file.is_none() {
        if let Some(parent) = self.path.parent() {
          fs::create_dir_all(parent)?;
        }
        self.file = Some(
          OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?,
        );
      }
      let Some(file) = self.file.as_mut() else {
        return Err(Error::Protocol);
      };
      let len = u32::try_from(body.len()).unwrap_or(u32::MAX).to_be_bytes();
      file.write_all(&len)?;
      file.write_all(body)?;
      file.write_all(&hash128(body).to_be_bytes())?;
      self.bytes = self
        .bytes
        .saturating_add(4 + body.len() as u64 + RECORD_TAIL_LEN as u64);
      wrote = true;
    }
    if let (true, true, Some(file)) = (wrote, durable, self.file.as_ref()) {
      sync_file_durable(file)?;
    }
    Ok(())
  }

  pub(crate) fn truncate(&mut self) -> Result<()> {
    self.file = None;
    self.bytes = 0;
    truncate_file(&self.path)
  }
}

/// Truncates (or creates) `path` and syncs the empty result.
pub(crate) fn truncate_file(path: &FsPath) -> Result<()> {
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent)?;
  }
  let file = OpenOptions::new()
    .create(true)
    .write(true)
    .truncate(true)
    .open(path)?;
  sync_file_all_durable(&file)?;
  Ok(())
}

/// Atomically replaces `path` with `data` (write, fsync, rename, fsync dir).
pub(crate) fn write_atomic(path: &FsPath, data: &[u8]) -> Result<()> {
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent)?;
  }
  let tmp = path.with_extension(format!("tmp.{}", process::id()));
  {
    let mut file = File::create(&tmp)?;
    file.write_all(data)?;
    sync_file_all_durable(&file)?;
  }
  fs::rename(&tmp, path)?;
  if let Some(parent) = path.parent() {
    sync_dir(parent)?;
  }
  Ok(())
}

#[cfg(unix)]
pub(crate) fn sync_dir(path: &FsPath) -> Result<()> {
  let file = File::open(path)?;
  sync_file_all_durable(&file)?;
  Ok(())
}

#[cfg(not(unix))]
fn sync_dir(_path: &FsPath) -> Result<()> {
  Ok(())
}

/// Sharded blob path for `key`.
#[must_use]
pub(crate) fn blob_path(chunks_dir: &FsPath, key: u128) -> PathBuf {
  let hex = format!("{key:032x}");
  chunks_dir.join(&hex[..2]).join(format!("{hex}.cnk"))
}

/// BLAKE3-derived content key for one chunk list.
#[must_use]
pub(crate) fn blob_key(chunk_li: &[ChunkMeta]) -> u128 {
  let body = encode_blob_body(chunk_li);
  let digest = blake3::hash(&body);
  let mut key = [0u8; 16];
  key.copy_from_slice(&digest.as_bytes()[..16]);
  u128::from_be_bytes(key)
}

fn encode_blob_body(chunk_li: &[ChunkMeta]) -> Vec<u8> {
  let cap = 5 + varint::encoded_len(chunk_li.len() as u64) + chunk_li.len() * CHUNK_META_WIRE_LEN;
  let res = mpath_codec::encode_vec_uninit(cap, |w| {
    w.buf(&BLOB_MAGIC)?;
    w.u8(BLOB_VERSION)?;
    w.varint(chunk_li.len() as u64)?;
    for chunk in chunk_li {
      chunk.encode(w)?;
    }
    Ok(())
  });
  res.unwrap_or_default()
}

fn decode_blob_body(raw: &[u8]) -> Result<Vec<ChunkMeta>> {
  let body = open_state(raw)?;
  let mut reader = Reader::new(body);
  let magic: [u8; 4] = reader.array()?;
  if magic != BLOB_MAGIC || reader.u8()? != BLOB_VERSION {
    return Err(Error::Protocol);
  }
  let cnt = usize::try_from(reader.varint()?).map_err(|_| Error::Protocol)?;
  if cnt > body.len() / CHUNK_META_WIRE_LEN {
    return Err(Error::Protocol);
  }
  let mut chunk_li = Vec::with_capacity(cnt);
  for _ in 0..cnt {
    chunk_li.push(ChunkMeta::decode(&mut reader)?);
  }
  Ok(chunk_li)
}

/// Writes a sealed chunk blob unless an identical one already exists.
pub(crate) fn write_blob(chunks_dir: &FsPath, key: u128, chunk_li: &[ChunkMeta]) -> Result<()> {
  let path = blob_path(chunks_dir, key);
  if path.exists() {
    return Ok(());
  }
  let sealed = seal_state(encode_blob_body(chunk_li));
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent)?;
  }
  let tmp = path.with_extension("tmp");
  {
    let mut file = File::create(&tmp)?;
    file.write_all(&sealed)?;
    // Blob ordering only needs data written, not a hardware barrier: a lost
    // blob degrades to a cache miss and is GC'd, never to wrong metadata.
    sync_file_data(&file)?;
  }
  fs::rename(&tmp, &path)?;
  Ok(())
}

fn read_blob(chunks_dir: &FsPath, key: u128) -> Result<Option<Vec<ChunkMeta>>> {
  let raw = match fs::read(blob_path(chunks_dir, key)) {
    Ok(raw) => raw,
    Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
    Err(err) => return Err(err.into()),
  };
  decode_blob_body(&raw).map(Some)
}

/// Bounded LRU of decoded chunk lists keyed by blob key.
#[derive(Debug)]
pub(crate) struct BlobStore {
  chunks_dir: PathBuf,
  cap: usize,
  lru: HashMap<u128, (Rc<[ChunkMeta]>, u64)>,
  tick: u64,
  load_cnt: u64,
}

impl BlobStore {
  pub(crate) fn new(chunks_dir: PathBuf, cap: usize) -> Self {
    Self {
      chunks_dir,
      cap,
      lru: HashMap::new(),
      tick: 0,
      load_cnt: 0,
    }
  }

  pub(crate) fn load(&mut self, key: u128) -> Result<Option<Rc<[ChunkMeta]>>> {
    if let Some((chunk_li, at)) = self.lru.get_mut(&key) {
      self.tick = self.tick.wrapping_add(1);
      *at = self.tick;
      return Ok(Some(Rc::clone(chunk_li)));
    }
    let Some(chunk_vec) = read_blob(&self.chunks_dir, key)? else {
      return Ok(None);
    };
    self.load_cnt = self.load_cnt.saturating_add(1);
    let chunk_li: Rc<[ChunkMeta]> = Rc::from(chunk_vec);
    if self.cap > 0 {
      self.tick = self.tick.wrapping_add(1);
      let at = self.tick;
      self.lru.insert(key, (Rc::clone(&chunk_li), at));
      self.evict();
    }
    Ok(Some(chunk_li))
  }

  fn evict(&mut self) {
    while self.lru.len() > self.cap {
      let Some((&victim, _)) = self.lru.iter().min_by_key(|(_, (_, at))| *at) else {
        break;
      };
      self.lru.remove(&victim);
    }
  }

  pub(crate) fn load_cnt(&self) -> u64 {
    self.load_cnt
  }

  pub(crate) fn lru_len(&self) -> usize {
    self.lru.len()
  }

  pub(crate) fn cap(&self) -> usize {
    self.cap
  }
}

/// Sweeps `chunks_dir`, deleting blob (and leftover temp) files whose key is
/// not live. `shard_li` restricts the walk to those shard directories, which
/// lets a normal save sweep only shards that changed. `dry_run` only measures.
pub(crate) fn gc_dir(
  chunks_dir: &FsPath,
  referenced_cnt: usize,
  is_live: impl Fn(u128) -> bool,
  shard_li: Option<&HashSet<u8>>,
  dry_run: bool,
) -> Result<GcStats> {
  let mut stats = GcStats {
    referenced_cnt,
    dry_run,
    ..GcStats::default()
  };
  let dir_li = match fs::read_dir(chunks_dir) {
    Ok(iter) => iter,
    Err(err) if err.kind() == ErrorKind::NotFound => return Ok(stats),
    Err(err) => return Err(err.into()),
  };
  for shard in dir_li {
    let shard = shard?;
    if !shard.file_type()?.is_dir() {
      continue;
    }
    if let Some(shard_li) = shard_li {
      let Some(shard_id) = shard
        .file_name()
        .to_str()
        .and_then(|name| u8::from_str_radix(name, 16).ok())
      else {
        continue;
      };
      if !shard_li.contains(&shard_id) {
        continue;
      }
    }
    for entry in fs::read_dir(shard.path())? {
      let entry = entry?;
      if !entry.file_type()?.is_file() {
        continue;
      }
      stats.scanned_cnt += 1;
      let name = entry.file_name();
      let Some(name) = name.to_str() else {
        continue;
      };
      let live = name
        .strip_suffix(".cnk")
        .filter(|hex| hex.len() == 32)
        .and_then(|hex| u128::from_str_radix(hex, 16).ok())
        .is_some_and(&is_live);
      if live {
        continue;
      }
      stats.orphan_cnt += 1;
      stats.freed_bytes = stats
        .freed_bytes
        .saturating_add(entry.metadata().map_or(0, |meta| meta.len()));
      if !dry_run {
        fs::remove_file(entry.path())?;
        stats.removed_cnt += 1;
      }
    }
  }
  Ok(stats)
}

#[cfg(test)]
mod tests {
  use std::{
    env::temp_dir,
    fs,
    path::{Path, PathBuf},
  };

  use super::{Replay, Wal, blob_key, blob_path, read_blob, write_atomic, write_blob};
  use crate::chunk::ChunkMeta;

  struct TempDir(PathBuf);

  impl TempDir {
    fn new(label: &str) -> Self {
      let mut rnd = [0u8; 8];
      getrandom::fill(&mut rnd).expect("entropy");
      let path = temp_dir().join(format!(
        "msync-store-{label}-{:016x}",
        u64::from_le_bytes(rnd)
      ));
      fs::create_dir_all(&path).expect("create temp dir");
      Self(path)
    }

    fn path(&self) -> &Path {
      &self.0
    }
  }

  impl Drop for TempDir {
    fn drop(&mut self) {
      let _ = fs::remove_dir_all(&self.0);
    }
  }

  fn chunk(len: u32, seed: u8) -> ChunkMeta {
    ChunkMeta {
      len,
      digest: [seed; 16],
    }
  }

  #[test]
  fn journal_round_trips_and_stops_at_torn_tail() {
    let dir = TempDir::new("wal");
    let path = dir.path().join("journal.log");
    let mut wal = Wal::new(path.clone());
    wal.append(b"first").expect("append first");
    wal.append(b"second").expect("append second");
    let replay: Replay = wal.replay().expect("replay");
    assert_eq!(
      replay.record_li,
      vec![b"first".to_vec(), b"second".to_vec()]
    );
    assert!(!replay.torn);
    let good_len = replay.good_len;

    let raw = fs::read(&path).expect("read journal");
    fs::write(&path, &raw[..raw.len() - 3]).expect("truncate tail");
    let replay = wal.replay().expect("replay torn");
    assert_eq!(replay.record_li, vec![b"first".to_vec()]);
    assert!(replay.torn);
    assert!(replay.good_len < good_len);

    // Corrupt the final record's checksum: recovery keeps only the prefix.
    fs::write(&path, &raw).expect("restore full journal");
    let mut raw = fs::read(&path).expect("read restored journal");
    *raw.last_mut().expect("non-empty") ^= 0xFF;
    fs::write(&path, &raw).expect("write corrupt");
    let replay = wal.replay().expect("replay corrupt");
    assert_eq!(replay.record_li, vec![b"first".to_vec()]);
    assert!(replay.torn);
  }

  #[test]
  fn blob_round_trips_and_is_content_addressed() {
    let dir = TempDir::new("blob");
    let chunk_li = vec![chunk(1024, 1), chunk(2048, 2)];
    let key = blob_key(&chunk_li);
    let other_key = blob_key(&[chunk(1024, 1)]);
    assert_ne!(key, other_key);
    write_blob(dir.path(), key, &chunk_li).expect("write blob");
    assert!(blob_path(dir.path(), key).exists());
    let got = read_blob(dir.path(), key)
      .expect("read blob")
      .expect("present");
    assert_eq!(got, chunk_li);
    assert!(
      read_blob(dir.path(), other_key)
        .expect("read missing")
        .is_none()
    );

    // Truncated blob is rejected instead of returning bogus chunks.
    let path = blob_path(dir.path(), key);
    let raw = fs::read(&path).expect("blob bytes");
    fs::write(&path, &raw[..raw.len() - 1]).expect("truncate blob");
    assert!(read_blob(dir.path(), key).is_err());
  }

  #[test]
  fn atomic_write_replaces_target() {
    let dir = TempDir::new("atomic");
    let path = dir.path().join("index.bin");
    write_atomic(&path, b"old").expect("first write");
    write_atomic(&path, b"new").expect("second write");
    assert_eq!(fs::read(&path).expect("read"), b"new");
  }

  #[test]
  fn durable_barriers_flush_a_real_file() {
    use std::io::Write as _;

    let dir = TempDir::new("barrier");
    let path = dir.path().join("journal.log");
    let mut file = fs::File::create(&path).expect("create");
    file.write_all(b"record").expect("write");
    super::sync_file_durable(&file).expect("journal barrier");
    super::sync_file_all_durable(&file).expect("checkpoint barrier");
    drop(file);
    assert_eq!(fs::read(&path).expect("read"), b"record");
  }
}
