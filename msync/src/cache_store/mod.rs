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

use ihash::{HashMap, HashMapExt, HashSet};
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
pub fn sync_file_durable(file: &File) -> io::Result<()> {
  full_fsync(file)
}

#[cfg(not(target_os = "macos"))]
pub fn sync_file_durable(file: &File) -> io::Result<()> {
  file.sync_data()
}

/// Barrier for checkpoint/index files, including their metadata.
#[cfg(target_os = "macos")]
pub fn sync_file_all_durable(file: &File) -> io::Result<()> {
  full_fsync(file)
}

#[cfg(not(target_os = "macos"))]
pub fn sync_file_all_durable(file: &File) -> io::Result<()> {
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
mod blob;
mod wal;

pub(crate) use blob::{BlobStore, gc_dir, truncate_file};
pub use blob::{blob_key, blob_path, read_blob, write_atomic, write_blob};
pub use wal::{Replay, Wal};
