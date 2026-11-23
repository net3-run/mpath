use bytes::Bytes;
use mpath_codec::{
  Encode, Reader, Result as CodecResult, Writer, encode_to_vec, encode_u32_framed,
};

use crate::{
  Error, Result,
  model::{decode_vec, encode_vec},
  proto::{frame::SyncFrame, types::SyncEntryMeta},
};

/// Encodes a [`SyncFrame`] prefixed with its 4-byte big-endian body length.
pub fn encode_wire_frame(frame: &SyncFrame) -> Result<Bytes> {
  let hint = match frame {
    SyncFrame::DataFrame { payload, path, .. } => payload.len() + path.encoded_len() + 96,
    SyncFrame::PackBatchFrame { payload, .. } | SyncFrame::ManifestBatch { payload, .. } => {
      payload.len() + 32
    }
    SyncFrame::RbsrRangeResp { leaf_entry_li, .. } => leaf_entry_li.len() * 128 + 256,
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
    cap += 160 + item.lengthy.entry.path.encoded_len() + item.chunk_li.len() * 44;
  }
  Ok(encode_to_vec(&ManifestSlice(entry_li), cap)?)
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

/// Encodes a `SyncEntryMeta` slice as a varint-prefixed list.
struct ManifestSlice<'a>(&'a [SyncEntryMeta]);

impl Encode for ManifestSlice<'_> {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    encode_vec(self.0, w)
  }
}
