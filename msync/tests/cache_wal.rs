//! Crash-consistency, lazy-load, and chunk-GC coverage for the persistent
//! chunk-state cache.

use std::{
  env::temp_dir,
  fs,
  path::{Path, PathBuf},
  rc::Rc,
};

use aok::{OK, Void};
use msync::{ChunkCache, ChunkMeta, FileChunkIndex, PayloadDigest, adaptive_chunk_spec};

struct TempDir(PathBuf);

impl TempDir {
  fn new(label: &str) -> Self {
    let mut rnd = [0u8; 8];
    getrandom::fill(&mut rnd).expect("entropy");
    let path = temp_dir().join(format!(
      "msync-cache-{label}-{:016x}",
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

fn digest(seed: u8) -> PayloadDigest {
  let mut bytes = [0u8; 32];
  for (idx, byte) in bytes.iter_mut().enumerate() {
    *byte = seed.wrapping_add(idx as u8);
  }
  PayloadDigest::from_bytes(bytes)
}

/// Builds a deterministic index with a non-empty chunk list.
fn make_index(seed: u8) -> FileChunkIndex {
  let size = 256 * 1024u64;
  let chunk_li: Vec<ChunkMeta> = (0..4)
    .map(|idx| ChunkMeta {
      len: (size / 4) as u32,
      digest: [seed.wrapping_add(idx as u8).wrapping_add(1); 16],
    })
    .collect();
  FileChunkIndex {
    mtime_ns: 1_000 + u64::from(seed),
    size,
    chunk_avg_len: u32::try_from(adaptive_chunk_spec(size).1).expect("avg fits u32"),
    root_digest: digest(seed),
    chunk_li: Rc::from(chunk_li),
  }
}

#[test]
fn journal_replay_after_torn_tail() -> Void {
  let dir = TempDir::new("wal");
  let root = dir.path();
  let a = make_index(1);
  let b = make_index(2);
  let c = make_index(3);

  {
    let mut cache = ChunkCache::open(root)?;
    cache.upsert("a.bin".into(), a.clone());
    cache.checkpoint(root)?;
  }

  // Simulate a crash after journaling `b` and `c` but before checkpointing.
  {
    let mut cache = ChunkCache::open(root)?;
    cache.upsert("b.bin".into(), b.clone());
    cache.upsert("c.bin".into(), c.clone());
  }
  let journal = ChunkCache::journal_path(root);
  let raw = fs::read(&journal)?;
  assert!(
    raw.len() > 5,
    "journal must record the uncheckpointed upserts"
  );
  // Half-written trailing frame: the `c` record is cut inside its payload.
  fs::write(&journal, &raw[..raw.len() - 5])?;

  let reopened = ChunkCache::open(root)?;
  assert_eq!(reopened.get_entry("a.bin"), Some(a.clone()));
  assert_eq!(reopened.get_entry("b.bin"), Some(b.clone()));
  assert_eq!(
    reopened.get_entry("c.bin"),
    None,
    "torn trailing record must be dropped, not half-applied"
  );
  assert_eq!(
    fs::metadata(&journal)?.len(),
    0,
    "replay must checkpoint and truncate the journal"
  );

  // Replaying again is a no-op: the durable prefix is idempotent.
  let again = ChunkCache::open(root)?;
  assert_eq!(again.get_entry("a.bin"), Some(a));
  assert_eq!(again.get_entry("b.bin"), Some(b));
  assert_eq!(again.get_entry("c.bin"), None);
  OK
}

#[test]
fn lazy_open_matches_eager_and_bounds_lru() -> Void {
  let dir = TempDir::new("lazy");
  let root = dir.path();
  let entry_li: Vec<(String, FileChunkIndex)> = (0..8)
    .map(|seed| (format!("f{seed}.bin"), make_index(seed as u8)))
    .collect();

  {
    let mut cache = ChunkCache::open(root)?;
    for (rel, index) in &entry_li {
      cache.upsert(rel.clone(), index.clone());
    }
    cache.checkpoint(root)?;
  }

  // Opening reads only the flat index, never the chunk lists.
  let lazy = ChunkCache::open_with_lru_cap(root, 3)?;
  assert_eq!(lazy.blob_load_cnt(), 0, "open must not read chunk metadata");
  assert_eq!(lazy.lru_cap(), 3);

  for (rel, expected) in &entry_li {
    assert_eq!(lazy.get_entry(rel).as_ref(), Some(expected));
  }
  assert_eq!(lazy.blob_load_cnt(), entry_li.len() as u64);
  assert_eq!(lazy.lru_len(), 3, "LRU must stay bounded");

  // A warm hit does not touch disk; an evicted entry does.
  let last = &entry_li[entry_li.len() - 1].0;
  assert!(lazy.get_entry(last).is_some());
  assert_eq!(lazy.blob_load_cnt(), entry_li.len() as u64);
  let first = &entry_li[0].0;
  assert!(lazy.get_entry(first).is_some());
  assert_eq!(lazy.blob_load_cnt(), entry_li.len() as u64 + 1);

  // Lazy hydration is identical to a wide (eager) cache over the same store.
  let eager = ChunkCache::open_with_lru_cap(root, 1024)?;
  for (rel, expected) in &entry_li {
    assert_eq!(eager.get_entry(rel).as_ref(), Some(expected));
  }
  assert_eq!(
    lazy.get_if_fresh(&entry_li[1].0, entry_li[1].1.mtime_ns, entry_li[1].1.size),
    Some(entry_li[1].1.clone())
  );
  OK
}

#[test]
fn gc_removes_orphans_and_keeps_live_chunks() -> Void {
  let dir = TempDir::new("gc");
  let root = dir.path();
  let a_old = make_index(10);
  let a_new = make_index(11);
  let b = make_index(12);

  {
    let mut cache = ChunkCache::open(root)?;
    cache.upsert("a.bin".into(), a_old.clone());
    cache.upsert("b.bin".into(), b.clone());
    cache.checkpoint(root)?;
  }
  // Replace `a.bin`: its previous chunk blob is now unreferenced.
  {
    let mut cache = ChunkCache::open(root)?;
    cache.upsert("a.bin".into(), a_new.clone());
    cache.checkpoint(root)?;
  }

  let cache = ChunkCache::open(root)?;
  let dry = cache.gc(root, true)?;
  assert!(dry.dry_run);
  assert_eq!(dry.referenced_cnt, 2);
  assert_eq!(dry.scanned_cnt, 3);
  assert_eq!(dry.orphan_cnt, 1);
  assert_eq!(dry.removed_cnt, 0);
  assert!(dry.freed_bytes > 0);

  let swept = cache.gc(root, false)?;
  assert_eq!(swept.orphan_cnt, 1);
  assert_eq!(swept.removed_cnt, 1);
  assert_eq!(swept.freed_bytes, dry.freed_bytes);
  assert_eq!(cache.gc(root, false)?.orphan_cnt, 0);

  // Live chunks still hydrate and survive a reopen.
  assert_eq!(cache.get_entry("a.bin"), Some(a_new.clone()));
  assert_eq!(cache.get_entry("b.bin"), Some(b.clone()));
  let reopened = ChunkCache::open(root)?;
  assert_eq!(reopened.get_entry("a.bin"), Some(a_new));
  assert_eq!(reopened.get_entry("b.bin"), Some(b));
  OK
}

#[test]
fn removed_entry_drops_blob_after_gc() -> Void {
  let dir = TempDir::new("gc-remove");
  let root = dir.path();
  let index = make_index(21);

  {
    let mut cache = ChunkCache::open(root)?;
    cache.upsert("gone.bin".into(), index);
    cache.checkpoint(root)?;
  }
  {
    let mut cache = ChunkCache::open(root)?;
    cache.remove("gone.bin");
    cache.checkpoint(root)?;
    assert!(cache.get_entry("gone.bin").is_none());
  }
  let cache = ChunkCache::open(root)?;
  assert_eq!(cache.gc(root, false)?.removed_cnt, 1);
  OK
}
