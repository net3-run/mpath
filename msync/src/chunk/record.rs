//! ChunkCache index serialization and journal record encoding.

use super::*;

impl ChunkCache {
  /// Serializes the flat index into a compact big-endian buffer with a
  /// trailing 16-byte `ihash128` integrity tail. Chunk lists are excluded.
  #[must_use]
  pub fn to_bytes(&self) -> Vec<u8> {
    let cnt = self.entry_map.len();
    let mut cap = 5 + varint::encoded_len(cnt as u64) + STATE_TAIL_LEN;
    for path in self.entry_map.keys() {
      cap += varint::encoded_len(path.len() as u64) + path.len() + CACHE_META_WIRE_LEN;
    }
    let res = mpath_codec::encode_vec_uninit(cap, |w| {
      w.buf(&CACHE_MAGIC)?;
      w.u8(CACHE_VERSION)?;
      w.varint(cnt as u64)?;
      for (path, meta) in &self.entry_map {
        path.encode(w)?;
        meta.encode(w)?;
      }
      Ok(())
    });
    debug_assert!(res.is_ok(), "ChunkCache::to_bytes exceeded reserved cap");
    seal_state(res.unwrap_or_default())
  }

  /// Deserializes an index buffer, rejecting a truncated body or a bad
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
    if magic != CACHE_MAGIC {
      return Err(Error::Protocol);
    }
    let version = r.u8()?;
    if version != CACHE_VERSION {
      return Ok(Self::new());
    }
    let cnt = usize::try_from(r.varint()?).map_err(|_| CodecError::Truncated)?;
    if cnt > raw.len() {
      return Err(Error::Protocol);
    }
    let mut entry_map = HashMap::with_capacity(cnt.min(4096));
    for _ in 0..cnt {
      let path = String::decode(&mut r)?;
      let meta = CacheMeta::decode(&mut r)?;
      entry_map.insert(path, meta);
    }
    if !r.is_empty() {
      return Err(Error::TrailingBytes);
    }
    let mut key_ref_cnt: HashMap<u128, u32> = HashMap::with_capacity(entry_map.len());
    for meta in entry_map.values() {
      if meta.chunk_cnt > 0 {
        *key_ref_cnt.entry(meta.chunk_key).or_insert(0) += 1;
      }
    }
    Ok(Self {
      entry_map,
      key_ref_cnt,
      io: RefCell::new(CacheIo::default()),
    })
  }
}

pub(super) fn encode_upsert(rel_path: &str, meta: &CacheMeta) -> Vec<u8> {
  let cap = 1 + varint::encoded_len(rel_path.len() as u64) + rel_path.len() + CACHE_META_WIRE_LEN;
  let res = mpath_codec::encode_vec_uninit(cap, |w| {
    w.u8(JOURNAL_OP_UPSERT)?;
    rel_path.encode(w)?;
    meta.encode(w)
  });
  res.unwrap_or_default()
}

pub(super) fn encode_remove(rel_path: &str) -> Vec<u8> {
  let cap = 1 + varint::encoded_len(rel_path.len() as u64) + rel_path.len();
  let res = mpath_codec::encode_vec_uninit(cap, |w| {
    w.u8(JOURNAL_OP_REMOVE)?;
    rel_path.encode(w)
  });
  res.unwrap_or_default()
}
