//! Durable `.msync/` state: integrity sealing and the single-writer lock.

use std::{
  cell::RefCell,
  fs::{self, File, OpenOptions, TryLockError, create_dir_all},
  io::ErrorKind,
  path::{Path as FsPath, PathBuf},
};

use ihash::hash128;

use crate::{Error, Result, cache_store::write_atomic, ignore::STATE_DIR};

/// Integrity tail appended to every persisted state file (16 B `ihash128`).
pub const STATE_TAIL_LEN: usize = 16;
const LOCK_FILE_NAME: &str = "state.lock";
/// Marker proving the previous session reached a clean shutdown.
///
/// A crash between a chunk-blob write and its journal append leaves a blob no
/// entry references. The marker's absence on the next open means a full orphan
/// sweep is due; a clean session removes the need for one.
pub const CLEAN_MARKER_NAME: &str = "clean";

/// Path of the clean-shutdown marker inside `<root>/.msync/`.
#[must_use]
pub fn clean_marker_path(root: &FsPath) -> PathBuf {
  root.join(STATE_DIR).join(CLEAN_MARKER_NAME)
}

/// Durably records that the session closed cleanly.
pub fn mark_clean_shutdown(root: &FsPath) -> Result<()> {
  write_atomic(&clean_marker_path(root), b"clean\n")
}

/// Consumes the marker, reporting whether a clean shutdown had been recorded.
pub fn take_clean_marker(root: &FsPath) -> Result<bool> {
  match fs::remove_file(clean_marker_path(root)) {
    Ok(()) => Ok(true),
    Err(err) if err.kind() == ErrorKind::NotFound => Ok(false),
    Err(err) => Err(err.into()),
  }
}

/// Appends a 16-byte `ihash128` integrity tail over `body`.
#[must_use]
pub fn seal_state(mut body: Vec<u8>) -> Vec<u8> {
  let tail = hash128(&body).to_be_bytes();
  body.extend_from_slice(&tail);
  body
}

/// Verifies the integrity tail and returns the body without it.
///
/// A truncated file or a mismatching tail both yield [`Error::Protocol`] so
/// callers discard the cache instead of trusting corrupt bytes.
pub fn open_state(raw: &[u8]) -> Result<&[u8]> {
  let Some(split) = raw.len().checked_sub(STATE_TAIL_LEN) else {
    return Err(Error::Protocol);
  };
  let (body, tail) = raw.split_at(split);
  if tail != hash128(body).to_be_bytes().as_slice() {
    return Err(Error::Protocol);
  }
  Ok(body)
}

/// Exclusive advisory lock on `<root>/.msync/state.lock`.
///
/// The lock is acquired lazily on the first state write, so a dry run or a
/// read-only session never creates `.msync/`. Once held it keeps a second
/// writer process (or a second context on the same root) from rewriting
/// `chunk_cache.bin` / `baseline.bin` concurrently. The lock is released when
/// the value drops, and the kernel also releases it if the process dies.
#[derive(Debug)]
pub struct StateLock {
  path: PathBuf,
  file: RefCell<Option<File>>,
}

impl StateLock {
  /// Creates a lazy lock handle; no filesystem work happens yet.
  #[must_use]
  pub fn new(root: &FsPath) -> Self {
    Self {
      path: root.join(STATE_DIR).join(LOCK_FILE_NAME),
      file: RefCell::new(None),
    }
  }

  /// Creates the state directory and acquires the writer lock on first use.
  ///
  /// # Errors
  ///
  /// Returns [`Error::StateLocked`] when another writer already holds the lock.
  pub fn ensure(&self) -> Result<()> {
    if self.file.borrow().is_some() {
      return Ok(());
    }
    if let Some(dir) = self.path.parent() {
      create_dir_all(dir)?;
    }
    let file = OpenOptions::new()
      .read(true)
      .write(true)
      .create(true)
      .truncate(false)
      .open(&self.path)?;
    match file.try_lock() {
      Ok(()) => {
        *self.file.borrow_mut() = Some(file);
        Ok(())
      }
      Err(TryLockError::WouldBlock) => Err(Error::StateLocked(self.path.clone())),
      Err(TryLockError::Error(err)) => Err(Error::Io(err)),
    }
  }
}
