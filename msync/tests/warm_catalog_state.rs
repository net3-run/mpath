//! Warm-start catalog persistence and read-only state loading.

use std::{
  env::temp_dir,
  fs, io,
  path::{Path, PathBuf},
  time::UNIX_EPOCH,
};

use aok::Void;
use hio::Runtime;
use msync::{
  BaselineMap, CatalogEntry, ChunkCache, Entry, Path as WillowPath, PayloadDigest, SubspaceId,
  SyncCatalog, Timestamp, chunk_bytes, payload_root,
  test_support::{load_local_state, metadata_mtime_ns, save_local_state},
};

struct TempDir(PathBuf);

impl TempDir {
  fn new(label: &str) -> Self {
    let mut rnd = [0u8; 8];
    getrandom::fill(&mut rnd).expect("entropy");
    let path = temp_dir().join(format!(
      "msync-catstate-{label}-{:016x}",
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
fn corrupt_state_files_load_as_empty() -> Void {
  let dir = TempDir::new("corrupt");
  let root = dir.path();
  let cache_path = ChunkCache::cache_path(root);
  fs::create_dir_all(cache_path.parent().expect("cache parent"))?;
  // Valid magic plus a corrupted integrity tail: the load must reject it.
  let mut cache_raw = ChunkCache::new().to_bytes();
  *cache_raw.last_mut().expect("non-empty cache") ^= 0xFF;
  fs::write(&cache_path, cache_raw)?;
  fs::write(BaselineMap::file_path(root), b"short")?;

  let (cache, baseline, _) = Runtime::new()?.block_on(load_local_state(root, false))?;
  assert!(cache.get_entry("any").is_none());
  assert!(baseline.get("any").is_none());
  Ok(())
}

#[test]
fn catalog_round_trips_through_local_state() -> Void {
  let dir = TempDir::new("roundtrip");
  let root = dir.path();
  let file = root.join("a.txt");
  fs::write(&file, b"alpha")?;
  let mtime_ns = metadata_mtime_ns(&fs::metadata(&file)?);
  let path = WillowPath::parse("a.txt")?;
  let entry = Entry::new(
    SubspaceId::from_bytes([3; 32]),
    path.clone(),
    Timestamp::new(mtime_ns),
    5,
    payload_root(b"alpha"),
  );
  let mut catalog = SyncCatalog::new();
  catalog.merge_scan(vec![CatalogEntry::live(
    entry,
    5,
    Vec::<msync::ChunkMeta>::new(),
  )]);
  let runtime = Runtime::new()?;
  let baseline = BaselineMap::new();
  runtime.block_on(save_local_state(
    root,
    &ChunkCache::new(),
    &baseline,
    Some(&catalog),
  ))?;

  let (_, _, warm) = runtime.block_on(load_local_state(root, false))?;
  assert_eq!(
    warm.to_bytes(),
    catalog.to_bytes(),
    "warm load must round-trip"
  );

  // A changed file size invalidates the persisted entry at load.
  fs::write(&file, b"alpha changed")?;
  let (_, _, stale) = runtime.block_on(load_local_state(root, false))?;
  assert!(stale.get(&path).is_none(), "stale entry must be dropped");

  // Saving the warm catalog after the merge persists the new state.
  let scan = {
    let meta = fs::metadata(&file)?;
    let data = fs::read(&file)?;
    let size = data.len() as u64;
    let (digest, chunk_li) = chunk_bytes(&data);
    let fresh = Entry::new(
      SubspaceId::from_bytes([3; 32]),
      path.clone(),
      Timestamp::new(metadata_mtime_ns(&meta)),
      size,
      digest,
    );
    vec![CatalogEntry::live(fresh, size, chunk_li)]
  };
  catalog.merge_scan(scan);
  runtime.block_on(save_local_state(
    root,
    &ChunkCache::new(),
    &baseline,
    Some(&catalog),
  ))?;
  let (_, _, reloaded) = runtime.block_on(load_local_state(root, false))?;
  assert_eq!(reloaded.to_bytes(), catalog.to_bytes());
  Ok(())
}

/// A read-only load (the path `--dry-run` takes) must not rewrite, truncate or
/// create a single byte under an existing `.msync/`.
#[test]
fn read_only_load_leaves_existing_state_untouched() -> Void {
  let dir = TempDir::new("readonly");
  let root = dir.path();
  let state = root.join(".msync");

  let mut catalog = SyncCatalog::new();
  catalog.put(CatalogEntry::live(
    Entry::new(
      SubspaceId::from_bytes([4; 32]),
      WillowPath::parse("a.txt")?,
      Timestamp::new(1),
      4,
      PayloadDigest::ZERO,
    ),
    4,
    Vec::<msync::ChunkMeta>::new(),
  ));
  catalog.checkpoint(root)?;
  // Leave a non-empty delta journal so replay has work to fold.
  catalog.put(CatalogEntry::live(
    Entry::new(
      SubspaceId::from_bytes([4; 32]),
      WillowPath::parse("b.txt")?,
      Timestamp::new(2),
      4,
      PayloadDigest::ZERO,
    ),
    4,
    Vec::<msync::ChunkMeta>::new(),
  ));
  catalog.save(root)?;
  assert!(fs::metadata(SyncCatalog::journal_path(root))?.len() > 0);

  let cache = ChunkCache::new();
  cache.checkpoint(root)?;
  BaselineMap::new().checkpoint(root)?;
  assert!(state.is_dir());

  let before = snapshot(&state)?;
  let (_cache, _baseline, _catalog) = Runtime::new()?.block_on(load_local_state(root, true))?;
  let after = snapshot(&state)?;
  assert_eq!(
    before, after,
    "read-only load must not touch .msync/ bytes, mtimes or entries"
  );
  Ok(())
}

type Snapshot = Vec<(String, u64, u64, u128)>;

/// Captures every entry under `base` with size, mtime and content digest.
fn snapshot(base: &Path) -> io::Result<Snapshot> {
  fn walk(base: &Path, dir: &Path, out: &mut Snapshot) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
      let entry = entry?;
      let path = entry.path();
      let rel = path
        .strip_prefix(base)
        .map_or_else(|_| path.clone(), Path::to_path_buf)
        .to_string_lossy()
        .into_owned();
      let meta = entry.metadata()?;
      let mtime_ns = meta
        .modified()?
        .duration_since(UNIX_EPOCH)
        .map_or(0, |dur| u64::try_from(dur.as_nanos()).unwrap_or(u64::MAX));
      let digest = if meta.is_file() {
        ihash::hash128(&fs::read(&path)?)
      } else {
        0
      };
      out.push((rel, meta.len(), mtime_ns, digest));
      if meta.is_dir() {
        walk(base, &path, out)?;
      }
    }
    Ok(())
  }

  let mut out = Vec::new();
  walk(base, base, &mut out)?;
  out.sort();
  Ok(out)
}
