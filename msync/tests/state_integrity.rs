//! Sealed-state integrity and single-writer lock regressions.

use std::{
  env::temp_dir,
  fs,
  path::{Path, PathBuf},
};

use msync::{
  BaselineMap, ChunkCache, Error,
  test_support::{STATE_TAIL_LEN, StateLock, open_state, seal_state},
};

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
  assert_eq!(sealed.len(), body.len() + STATE_TAIL_LEN);
  assert_eq!(open_state(&sealed).expect("valid tail"), body.as_slice());
}
