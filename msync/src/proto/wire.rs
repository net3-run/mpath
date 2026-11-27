use bytes::Bytes;
use mpath_codec::{
  Encode, Reader, Result as CodecResult, Writer, encode_to_vec, encode_u32_framed,
};

use crate::{
  Error, Result,
  chunk::ChunkMeta,
  model::{decode_vec, encode_vec},
  proto::{frame::SyncFrame, types::SyncEntryMeta},
};

/// Encodes a [`SyncFrame`] prefixed with its 4-byte big-endian body length.
pub fn encode_wire_frame(frame: &SyncFrame) -> Result<Bytes> {
  let hint = match frame {
    SyncFrame::DataFrame { payload, .. } => payload.len() + 64,
    SyncFrame::ChunkSig { payload, .. }
    | SyncFrame::PackBatchFrame { payload, .. }
    | SyncFrame::ManifestBatch { payload, .. } => payload.len() + 32,
    SyncFrame::RbsrRangeResp { subslice_li, .. } => subslice_li.len() * 64 + 128,
    SyncFrame::NotifyDelta {
      upsert_li,
      tombstone_li,
      ..
    } => (upsert_li.len() + tombstone_li.len()) * 128 + 256,
    _ => 512,
  };
  Ok(Bytes::from(encode_u32_framed(frame, hint)?))
}

/// Encodes a slice of [`SyncEntryMeta`] into a raw buffer for `ManifestBatch`.
pub fn encode_manifest_list(entry_li: &[SyncEntryMeta]) -> Result<Vec<u8>> {
  let mut cap = 16usize;
  for item in entry_li {
    cap += 112 + item.lengthy.entry.path.encoded_len();
  }
  Ok(encode_to_vec(&SliceWrapper(entry_li), cap)?)
}

/// Decodes `Vec<SyncEntryMeta>` from a decompressed `ManifestBatch` payload.
pub fn decode_manifest_list(raw: &[u8]) -> Result<Vec<SyncEntryMeta>> {
  let mut r = Reader::new(raw);
  let list = decode_vec(&mut r)?;
  if !r.is_empty() {
    return Err(Error::TrailingBytes);
  }
  Ok(list)
}

/// Encodes a slice of 20-byte [`ChunkMeta`] into a raw buffer for `ChunkSig`.
pub fn encode_chunk_list(chunk_li: &[ChunkMeta]) -> Result<Vec<u8>> {
  let cap = 16 + chunk_li.len().saturating_mul(20);
  Ok(encode_to_vec(&SliceWrapper(chunk_li), cap)?)
}

/// Decodes `Vec<ChunkMeta>` from a decompressed `ChunkSig` payload.
pub fn decode_chunk_list(raw: &[u8]) -> Result<Vec<ChunkMeta>> {
  let mut r = Reader::new(raw);
  let list = decode_vec(&mut r)?;
  if !r.is_empty() {
    return Err(Error::TrailingBytes);
  }
  Ok(list)
}

/// Encodes a slice as a varint-prefixed list.
struct SliceWrapper<'a, T>(&'a [T]);

impl<T: Encode> Encode for SliceWrapper<'_, T> {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    encode_vec(self.0, w)
  }
}
