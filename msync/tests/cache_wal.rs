//! Crash-consistency, lazy-load, and chunk-GC coverage for the persistent
//! chunk-state cache.

use std::{
  env::temp_dir,
  fs,
  path::{Path, PathBuf},
  rc::Rc,
  time::UNIX_EPOCH,
};

use aok::{OK, Void};
use msync::{
  BaselineMap, CatalogEntry, ChunkCache, ChunkMeta, Entry, Error, FileChunkIndex,
  Path as WillowPath, PayloadDigest, SubspaceId, SyncCatalog, Timestamp, adaptive_chunk_spec,
};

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
  drop(reopened);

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

  assert_eq!(
    lazy.get_if_fresh(&entry_li[1].0, entry_li[1].1.mtime_ns, entry_li[1].1.size),
    Some(entry_li[1].1.clone())
  );
  // Lazy hydration is identical to a wide (eager) cache over the same store.
  drop(lazy);
  let eager = ChunkCache::open_with_lru_cap(root, 1024)?;
  for (rel, expected) in &entry_li {
    assert_eq!(eager.get_entry(rel).as_ref(), Some(expected));
  }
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
  drop(cache);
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

#[test]
fn baseline_torn_tail_falls_back_to_checkpoint() -> Void {
  let dir = TempDir::new("baseline-wal");
  let root = dir.path();
  {
    let mut baseline = BaselineMap::new();
    baseline.set("a.txt".into(), digest(1));
    baseline.set("b.txt".into(), digest(2));
    baseline.checkpoint(root)?;
    assert_eq!(
      fs::metadata(BaselineMap::journal_path(root))?.len(),
      0,
      "checkpoint must truncate the baseline journal"
    );
    baseline.set("c.txt".into(), digest(3));
    baseline.save(root)?;
    baseline.set("d.txt".into(), digest(4));
    baseline.save(root)?;
  }

  // Cut the last frame (`d`) inside its payload; `c` stays durable.
  let journal = BaselineMap::journal_path(root);
  let raw = fs::read(&journal)?;
  assert!(raw.len() > 5);
  fs::write(&journal, &raw[..raw.len() - 5])?;

  let mut loaded = BaselineMap::from_bytes(&fs::read(BaselineMap::file_path(root))?)?;
  loaded.replay(root)?;
  assert_eq!(loaded.get("a.txt"), Some(digest(1)));
  assert_eq!(loaded.get("b.txt"), Some(digest(2)));
  assert_eq!(loaded.get("c.txt"), Some(digest(3)));
  assert_eq!(loaded.get("d.txt"), None, "torn tail must not half-apply");
  assert_eq!(
    fs::metadata(&journal)?.len(),
    0,
    "replay must fold the durable prefix into a checkpoint"
  );

  // The folded checkpoint alone now reproduces the same map.
  let reloaded = BaselineMap::from_bytes(&fs::read(BaselineMap::file_path(root))?)?;
  assert_eq!(reloaded.get("c.txt"), Some(digest(3)));
  assert_eq!(reloaded.get("d.txt"), None);
  OK
}

#[test]
fn catalog_torn_tail_falls_back_to_checkpoint() -> Void {
  let dir = TempDir::new("catalog-wal");
  let root = dir.path();
  let entry = |name: &str, seed: u8| {
    CatalogEntry::live(
      Entry::new(
        SubspaceId::from_bytes([7; 32]),
        WillowPath::parse(name).expect("path"),
        Timestamp::new(u64::from(seed)),
        4,
        digest(seed),
      ),
      4,
      Vec::<ChunkMeta>::new(),
    )
  };
  {
    let mut catalog = SyncCatalog::new();
    catalog.put(entry("a.txt", 1));
    catalog.put(entry("b.txt", 2));
    catalog.checkpoint(root)?;
    assert_eq!(fs::metadata(SyncCatalog::journal_path(root))?.len(), 0);
    catalog.put(entry("c.txt", 3));
    catalog.save(root)?;
    catalog.put(entry("d.txt", 4));
    catalog.save(root)?;
  }

  let journal = SyncCatalog::journal_path(root);
  let raw = fs::read(&journal)?;
  assert!(raw.len() > 5);
  fs::write(&journal, &raw[..raw.len() - 5])?;

  let catalog = SyncCatalog::load(root)?;
  assert!(catalog.get(&WillowPath::parse("a.txt")?).is_some());
  assert!(catalog.get(&WillowPath::parse("b.txt")?).is_some());
  assert!(catalog.get(&WillowPath::parse("c.txt")?).is_some());
  assert!(
    catalog.get(&WillowPath::parse("d.txt")?).is_none(),
    "torn catalog tail must not half-apply"
  );
  assert_eq!(fs::metadata(&journal)?.len(), 0);
  OK
}

#[test]
fn second_opener_rejected_then_accepted_after_drop() -> Void {
  let dir = TempDir::new("lock");
  let root = dir.path();
  {
    let mut first = ChunkCache::open(root)?;
    first.upsert("a.bin".into(), make_index(31));
    first.checkpoint(root)?;
    assert!(
      matches!(ChunkCache::open(root), Err(Error::StateLocked(_))),
      "a concurrent opener must fail fast"
    );
  }
  let reopened = ChunkCache::open(root)?;
  assert!(reopened.get_entry("a.bin").is_some());
  OK
}

#[test]
fn incremental_gc_equals_full_gc_and_keeps_live_blobs() -> Void {
  let prepare = |label: &str,
                 incremental: bool|
   -> aok::Result<(TempDir, FileChunkIndex, FileChunkIndex, msync::GcStats)> {
    let dir = TempDir::new(label);
    let root = dir.path();
    let a_old = make_index(41);
    let a_new = make_index(42);
    let b = make_index(43);
    {
      let mut cache = ChunkCache::open(root)?;
      cache.upsert("a.bin".into(), a_old);
      cache.upsert("b.bin".into(), b.clone());
      cache.checkpoint(root)?;
    }
    // Re-open, replace `a.bin`, and sweep in the same session so the dirty
    // shard set is live.
    let mut cache = ChunkCache::open(root)?;
    cache.upsert("a.bin".into(), a_new.clone());
    cache.checkpoint(root)?;
    let dry = cache.gc_dirty(root, true)?;
    assert_eq!(dry.orphan_cnt, 1, "dry run must count the replaced blob");
    assert_eq!(dry.removed_cnt, 0);
    let swept = if incremental {
      cache.gc_dirty(root, false)?
    } else {
      cache.gc(root, false)?
    };
    assert_eq!(swept.orphan_cnt, 1);
    assert_eq!(swept.removed_cnt, 1);
    assert!(swept.freed_bytes > 0);
    assert_eq!(cache.gc_dirty(root, false)?.orphan_cnt, 0);
    assert_eq!(cache.get_entry("a.bin"), Some(a_new.clone()));
    assert_eq!(cache.get_entry("b.bin"), Some(b.clone()));
    // A full sweep later finds nothing extra.
    let full_after = cache.gc(root, false)?;
    assert_eq!(full_after.removed_cnt, 0);
    Ok((dir, a_new, b, swept))
  };

  let (inc_dir, inc_a, inc_b, inc) = prepare("gc-inc", true)?;
  let (full_dir, full_a, full_b, full) = prepare("gc-full", false)?;
  assert_eq!(inc.orphan_cnt, full.orphan_cnt);
  assert_eq!(inc.removed_cnt, full.removed_cnt);
  assert_eq!(inc.freed_bytes, full.freed_bytes);
  assert!(
    inc.scanned_cnt <= full.scanned_cnt,
    "incremental GC must not scan more shards than a full sweep"
  );
  {
    let cache = ChunkCache::open(inc_dir.path())?;
    assert_eq!(cache.get_entry("a.bin"), Some(inc_a));
    assert_eq!(cache.get_entry("b.bin"), Some(inc_b));
  }
  {
    let cache = ChunkCache::open(full_dir.path())?;
    assert_eq!(cache.gc(full_dir.path(), false)?.removed_cnt, 0);
    assert_eq!(cache.get_entry("a.bin"), Some(full_a));
    assert_eq!(cache.get_entry("b.bin"), Some(full_b));
  }
  OK
}

#[test]
fn checkpoint_truncates_the_journal() -> Void {
  let dir = TempDir::new("checkpoint");
  let root = dir.path();
  let mut cache = ChunkCache::open(root)?;
  cache.upsert("a.bin".into(), make_index(51));
  let journal = ChunkCache::journal_path(root);
  assert!(fs::metadata(&journal)?.len() > 0);
  cache.checkpoint(root)?;
  assert_eq!(fs::metadata(&journal)?.len(), 0);

  let mut baseline = BaselineMap::new();
  baseline.set("a.bin".into(), digest(51));
  baseline.save(root)?;
  assert!(fs::metadata(BaselineMap::journal_path(root))?.len() > 0);
  baseline.checkpoint(root)?;
  assert_eq!(fs::metadata(BaselineMap::journal_path(root))?.len(), 0);

  let mut catalog = SyncCatalog::new();
  catalog.put(CatalogEntry::live(
    Entry::new(
      SubspaceId::from_bytes([9; 32]),
      WillowPath::parse("a.bin")?,
      Timestamp::new(1),
      4,
      digest(51),
    ),
    4,
    Vec::<ChunkMeta>::new(),
  ));
  catalog.save(root)?;
  assert!(fs::metadata(SyncCatalog::journal_path(root))?.len() > 0);
  catalog.checkpoint(root)?;
  assert_eq!(fs::metadata(SyncCatalog::journal_path(root))?.len(), 0);
  OK
}

/// Builds the catalog entries a local walk would produce for `root`.
fn scan_tree(root: &Path, subspace: SubspaceId) -> aok::Result<Vec<CatalogEntry>> {
  let mut name_li: Vec<String> = fs::read_dir(root)?
    .filter_map(|entry| {
      let entry = entry.ok()?;
      entry.file_type().ok()?.is_file().then(|| {
        entry
          .file_name()
          .to_str()
          .map(ToOwned::to_owned)
          .unwrap_or_default()
      })
    })
    .filter(|name| !name.is_empty() && !name.starts_with('.'))
    .collect();
  name_li.sort_unstable();
  name_li
    .iter()
    .map(|name| {
      let path = root.join(name);
      let meta = fs::metadata(&path)?;
      let mtime_ns = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_or(0, |dur| u64::try_from(dur.as_nanos()).unwrap_or(u64::MAX));
      let data = fs::read(&path)?;
      let size = data.len() as u64;
      let (root_digest, chunk_li) = msync::chunk_bytes(&data);
      let entry = Entry::new(
        subspace,
        WillowPath::parse(name)?,
        Timestamp::new(mtime_ns),
        size,
        root_digest,
      );
      Ok(CatalogEntry::live(entry, size, chunk_li))
    })
    .collect()
}

#[test]
fn warm_catalog_merge_matches_rebuild() -> Void {
  let dir = TempDir::new("warm-merge");
  let root = dir.path();
  let subspace = SubspaceId::from_bytes([5; 32]);
  fs::write(root.join("a.txt"), b"alpha")?;
  fs::write(root.join("b.txt"), b"bravo bravo bravo")?;

  // First session: cold checkpoint absorbs the scan.
  {
    let mut catalog = SyncCatalog::load(root)?;
    let merge = catalog.merge_scan(scan_tree(root, subspace)?);
    assert_eq!(
      (merge.reused_cnt, merge.added_cnt, merge.dropped_cnt),
      (0, 2, 0)
    );
    catalog.checkpoint(root)?;
  }
  assert!(SyncCatalog::catalog_path(root).exists());
  let rebuild = SyncCatalog::from_entry_li(scan_tree(root, subspace)?);

  // Second session: the warm checkpoint is fully reused and matches a rebuild.
  {
    let mut catalog = SyncCatalog::load(root)?;
    assert_eq!(catalog.retain_fresh(root), 0, "fresh tree must validate");
    let merge = catalog.merge_scan(scan_tree(root, subspace)?);
    assert_eq!(
      (merge.reused_cnt, merge.added_cnt, merge.dropped_cnt),
      (2, 0, 0),
      "an unchanged tree must never be reindexed"
    );
    assert_eq!(
      catalog.to_bytes(),
      rebuild.to_bytes(),
      "warm start must equal a from-scratch rebuild"
    );
    catalog.save(root)?;
    assert_eq!(
      fs::metadata(SyncCatalog::journal_path(root))?.len(),
      0,
      "a no-change warm save must not journal anything"
    );
  }

  // Third session: stale entries are dropped, changed and new files added.
  fs::remove_file(root.join("b.txt"))?;
  fs::write(root.join("a.txt"), b"alpha changed")?;
  fs::write(root.join("c.txt"), b"charlie")?;
  let warm = {
    let mut catalog = SyncCatalog::load(root)?;
    let stale = catalog.retain_fresh(root);
    assert!(
      stale > 0,
      "deleted and resized files must be dropped at load"
    );
    let merge = catalog.merge_scan(scan_tree(root, subspace)?);
    assert_eq!(merge.reused_cnt, 0);
    assert_eq!(merge.added_cnt, 2);
    assert!(catalog.get(&WillowPath::parse("b.txt")?).is_none());
    catalog
  };
  let rebuilt = SyncCatalog::from_entry_li(scan_tree(root, subspace)?);
  assert_eq!(
    warm.to_bytes(),
    rebuilt.to_bytes(),
    "warm start must converge to a rebuild after changes"
  );
  OK
}

#[test]
fn retain_fresh_keeps_only_current_entries() -> Void {
  let dir = TempDir::new("retain");
  let root = dir.path();
  let subspace = SubspaceId::from_bytes([6; 32]);
  fs::write(root.join("present.txt"), b"present")?;
  let gone_path = WillowPath::parse("gone.txt")?;
  let present_path = WillowPath::parse("present.txt")?;

  // Live entries that match size and mtime survive untouched.
  let mut live = SyncCatalog::from_entry_li(scan_tree(root, subspace)?);
  assert_eq!(live.retain_fresh(root), 0);
  assert!(live.get(&present_path).is_some());

  // A tombstone for an absent path survives a reload and revalidation.
  live.put(CatalogEntry::tombstone_entry(Entry::new(
    subspace,
    gone_path.clone(),
    Timestamp::new(7),
    0,
    digest(7),
  )));
  live.checkpoint(root)?;
  let mut loaded = SyncCatalog::load(root)?;
  assert_eq!(loaded.retain_fresh(root), 0);
  assert!(
    loaded.get(&gone_path).is_some_and(|item| item.tombstone),
    "tombstone for an absent path survives"
  );
  assert!(loaded.get(&present_path).is_some());

  // Resurrecting the deleted path invalidates the tombstone.
  fs::write(root.join("gone.txt"), b"back")?;
  assert_eq!(loaded.retain_fresh(root), 1);
  assert!(loaded.get(&gone_path).is_none());

  // A tombstone whose path still exists is stale and is dropped.
  let mut stale = SyncCatalog::from_entry_li(vec![CatalogEntry::tombstone_entry(Entry::new(
    subspace,
    present_path,
    Timestamp::new(8),
    0,
    digest(8),
  ))]);
  assert_eq!(stale.retain_fresh(root), 1);
  assert!(stale.is_empty());
  OK
}

#[test]
fn crash_orphan_sweep_tracks_the_clean_marker() -> Void {
  let dir = TempDir::new("orphan");
  let root = dir.path();
  let live = make_index(61);
  {
    let mut cache = ChunkCache::open(root)?;
    cache.upsert("live.bin".into(), live.clone());
    cache.checkpoint(root)?;
    ChunkCache::mark_clean_shutdown(root)?;
  }

  let shard = |hex: &str, key: u128| {
    let dir = ChunkCache::chunk_dir(root).join(hex);
    fs::create_dir_all(&dir).map(|()| dir.join(format!("{key:032x}.cnk")))
  };
  // A blob left behind when the prior session died between blob write and
  // journal append.
  let orphan_a = shard("ab", 0xAB00_0000_0000_0000_0000_0000_0000_0000)?;
  fs::write(&orphan_a, b"orphan-a")?;

  // Clean marker present: no full sweep, the out-of-band blob is untouched.
  {
    let cache = ChunkCache::open(root)?;
    let stats = cache.gc_dirty(root, false)?;
    assert_eq!(
      stats.scanned_cnt, 0,
      "a clean shutdown must not scan shards"
    );
    assert_eq!(stats.removed_cnt, 0);
  }
  assert!(orphan_a.exists());

  // No marker: the next session schedules one full sweep and reclaims both
  // the older orphan and the one written before this open.
  let orphan_b = shard("cd", 0xCD00_0000_0000_0000_0000_0000_0000_0000)?;
  fs::write(&orphan_b, b"orphan-b")?;
  {
    let cache = ChunkCache::open(root)?;
    let stats = cache.gc_dirty(root, false)?;
    assert_eq!(stats.removed_cnt, 2, "crash orphans must be reclaimed");
    assert!(!orphan_a.exists());
    assert!(!orphan_b.exists());
    assert_eq!(cache.get_entry("live.bin"), Some(live));
    cache.checkpoint(root)?;
    ChunkCache::mark_clean_shutdown(root)?;
  }
  OK
}
