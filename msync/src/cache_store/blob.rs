//! Content-addressed chunk blobs, atomic writes and GC.

use super::*;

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
pub fn write_atomic(path: &FsPath, data: &[u8]) -> Result<()> {
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent)?;
  }
  let tmp = path.with_extension(format!("tmp.{}", process::id()));
  let res = (|| -> Result<()> {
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
  })();
  if res.is_err() {
    let _ = fs::remove_file(&tmp);
  }
  res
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
pub fn blob_path(chunks_dir: &FsPath, key: u128) -> PathBuf {
  let hex = format!("{key:032x}");
  chunks_dir.join(&hex[..2]).join(format!("{hex}.cnk"))
}

/// BLAKE3-derived content key for one chunk list.
#[must_use]
pub fn blob_key(chunk_li: &[ChunkMeta]) -> u128 {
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
  if !reader.is_empty() {
    return Err(Error::TrailingBytes);
  }
  Ok(chunk_li)
}

/// Writes a sealed chunk blob unless an identical one already exists.
pub fn write_blob(chunks_dir: &FsPath, key: u128, chunk_li: &[ChunkMeta]) -> Result<()> {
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

pub fn read_blob(chunks_dir: &FsPath, key: u128) -> Result<Option<Vec<ChunkMeta>>> {
  let raw = match fs::read(blob_path(chunks_dir, key)) {
    Ok(raw) => raw,
    Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
    Err(err) => return Err(err.into()),
  };
  decode_blob_body(&raw).map(Some)
}

type BlobLruVal = (Rc<[ChunkMeta]>, u64);

/// Bounded LRU of decoded chunk lists keyed by blob key.
#[derive(Debug)]
pub(crate) struct BlobStore {
  chunks_dir: PathBuf,
  cap: usize,
  lru: HashMap<u128, BlobLruVal>,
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
