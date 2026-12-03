//! Catalog entry wire codec and journal record encoding.

use super::*;

impl Encode for CatalogEntry {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    self.lengthy.encode(w)?;
    w.u8(u8::from(self.tombstone))?;
    w.u32_be(self.chunk_avg_len)?;
    encode_vec(w, &self.chunk_li)
  }
}

impl<'de> Decode<'de> for CatalogEntry {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let lengthy = LengthyEntry::decode(r)?;
    let tombstone = r.u8()? != 0;
    let chunk_avg_len = r.u32_be()?;
    let chunk_li: Vec<ChunkMeta> = decode_vec(r)?;
    let chunk_off_li = chunk_offset_li(&chunk_li);
    Ok(Self {
      fingerprint: EntryFingerprint::of_catalog(&lengthy.entry, tombstone),
      lengthy,
      tombstone,
      chunk_avg_len,
      chunk_li: chunk_li.into(),
      chunk_off_li: chunk_off_li.into(),
    })
  }
}

pub(super) fn catalog_entry_len(item: &CatalogEntry) -> usize {
  // Entry: subspace 32 + path (varint + text) + timestamp 8 + len 8 + digest 32,
  // then available 8, tombstone 1, avg 4, and the chunk-list count/records.
  let path = item.lengthy.entry.path.as_rel();
  32 + varint::encoded_len(path.len() as u64)
    + path.len()
    + 8
    + 8
    + 32
    + 8
    + 1
    + 4
    + varint::encoded_len(item.chunk_li.len() as u64)
    + item.chunk_li.len() * 20
}

pub(super) fn encode_upsert_record(item: &CatalogEntry) -> Vec<u8> {
  let res = mpath_codec::encode_vec_uninit(1 + catalog_entry_len(item) + 16, |w| {
    w.u8(CATALOG_OP_UPSERT)?;
    item.encode(w)
  });
  res.unwrap_or_default()
}

pub(super) fn encode_remove_record(path: &Path) -> Vec<u8> {
  let rel_len = path.as_rel().len();
  let res =
    mpath_codec::encode_vec_uninit(1 + varint::encoded_len(rel_len as u64) + rel_len, |w| {
      w.u8(CATALOG_OP_REMOVE)?;
      path.encode(w)
    });
  res.unwrap_or_default()
}
