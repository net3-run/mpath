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

#[cfg(test)]
mod tests {
  use std::{
    env::temp_dir,
    fs,
    path::{Path, PathBuf},
  };

  use super::{StateLock, open_state, seal_state};
  use crate::{Error, chunk::ChunkCache, space::BaselineMap};

  struct TempDir(PathBuf);

  impl TempDir {
    fn new(label: &str) -> Self {
      let mut rnd = [0u8; 8];
      getrandom::fill(&mut rnd).expect("entropy");
      let path = temp_dir().join(format!(
        "msync-state-{label}-{:016x}",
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

  #[test]
  fn truncated_cache_is_rejected() {
    let raw = ChunkCache::new().to_bytes();
    let truncated = &raw[..raw.len() - 1];
    assert!(matches!(
      ChunkCache::from_bytes(truncated),
      Err(Error::Protocol)
    ));
    let base = BaselineMap::new().to_bytes();
    assert!(matches!(
      BaselineMap::from_bytes(&base[..base.len() - 1]),
      Err(Error::Protocol)
    ));
  }

  #[test]
  fn bad_cache_tail_is_rejected() {
    let mut raw = ChunkCache::new().to_bytes();
    *raw.last_mut().expect("non-empty cache file") ^= 0xFF;
    assert!(matches!(ChunkCache::from_bytes(&raw), Err(Error::Protocol)));
    let mut base = BaselineMap::new().to_bytes();
    *base.last_mut().expect("non-empty baseline file") ^= 0xFF;
    assert!(matches!(
      BaselineMap::from_bytes(&base),
      Err(Error::Protocol)
    ));
  }

  #[test]
  fn state_lock_refuses_second_writer() {
    let dir = TempDir::new("lock");
    let first = StateLock::new(dir.path());
    first.ensure().expect("first lock");
    let second = StateLock::new(dir.path());
    assert!(matches!(second.ensure(), Err(Error::StateLocked(_))));
    drop(first);
    StateLock::new(dir.path())
      .ensure()
      .expect("lock reacquired after release");
  }

  #[test]
  fn seal_round_trips() {
    let body = b"msync durable state".to_vec();
    let sealed = seal_state(body.clone());
    assert_eq!(sealed.len(), body.len() + super::STATE_TAIL_LEN);
    assert_eq!(open_state(&sealed).expect("valid tail"), body.as_slice());
  }
}
