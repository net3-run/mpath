use bytes::Bytes;
use mpath_codec::{Encode, Result as CodecResult, Writer};
use mpath_core::StreamClass;

use crate::{
  auth::SeedPolicy,
  model::{Area, AreaSlice, Path, PayloadDigest, SubspaceId, Summary, encode_bytes, encode_vec},
  proto::types::{
    ChunkSelection, ConflictPolicy, SyncEntryMeta, SyncMode, SyncPathRule, TombstoneMeta,
  },
};

/// Wire protocol frames exchanged over multipath streams (big-endian, zero serde).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncFrame {
  AuthChallenge {
    version: u16,
    subspace: SubspaceId,
    nonce: [u8; 32],
  },
  HandshakeReq {
    version: u16,
    subspace: SubspaceId,
    client_nonce: [u8; 32],
    proof: Vec<u8>,
    scope_prefix: Path,
    mode: SyncMode,
    conflict_policy: ConflictPolicy,
  },
  HandshakeAck {
    accepted: bool,
    server_subspace: SubspaceId,
    server_proof: Vec<u8>,
    seed_policy: SeedPolicy,
    reason: String,
  },
  Subscribe {
    area: Area,
    mode: SyncMode,
    epoch: u64,
    rule_li: Vec<SyncPathRule>,
  },
  RbsrRangeReq {
    req_id: u32,
    slice: AreaSlice,
    summary: Summary,
  },
  RbsrRangeResp {
    req_id: u32,
    matched: bool,
    subslice_li: Vec<(AreaSlice, Summary)>,
  },
  ManifestBatch {
    batch_id: u32,
    is_last: bool,
    comp_type: u8,
    payload: Bytes,
  },
  GetSig {
    req_id: u32,
    file_id: u32,
    expected_root: PayloadDigest,
  },
  ChunkSig {
    req_id: u32,
    file_id: u32,
    /// Manifest root the chunk list was derived from; binds the list to the
    /// authenticated file digest so a full download may skip a re-hash.
    root_digest: PayloadDigest,
    chunk_avg_len: u32,
    comp_type: u8,
    payload: Bytes,
  },
  ChunkNeed {
    req_id: u32,
    file_id: u32,
    expected_root: PayloadDigest,
    stream_class: StreamClass,
    retry: bool,
    selection: ChunkSelection,
  },
  PackNeed {
    req_id: u32,
    stream_class: StreamClass,
    item_li: Vec<(u32, PayloadDigest)>,
  },
  DataFrame {
    req_id: u32,
    file_id: u32,
    chunk_index: u32,
    offset: u64,
    raw_len: u32,
    chunk_digest: [u8; 16],
    comp_type: u8,
    payload: Bytes,
  },
  PackBatchFrame {
    batch_id: u32,
    comp_type: u8,
    raw_len: u32,
    payload: Bytes,
  },
  Tombstone(TombstoneMeta),
  NotifyDelta {
    epoch: u64,
    upsert_li: Vec<SyncEntryMeta>,
    tombstone_li: Vec<TombstoneMeta>,
  },
  TransferCc {
    req_id: u32,
    stream_class: StreamClass,
  },
  Done {
    epoch: u64,
    root_digest: PayloadDigest,
    logical_byte_cnt: u64,
    file_cnt: u64,
  },
  ErrorMsg {
    code: u16,
    message: String,
  },
}

fn encode_area(area: &Area, w: &mut Writer<'_>) -> CodecResult<()> {
  area.subspace_start.encode(w)?;
  area.subspace_end.encode(w)?;
  area.path_prefix.encode(w)?;
  area.time_start.encode(w)?;
  area.time_end.encode(w)
}

fn encode_subslice_li(li: &[(AreaSlice, Summary)], w: &mut Writer<'_>) -> CodecResult<()> {
  w.varint(li.len() as u64)?;
  for (slice, summary) in li {
    slice.encode(w)?;
    summary.encode(w)?;
  }
  Ok(())
}

impl Encode for SyncFrame {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    match self {
      Self::AuthChallenge {
        version,
        subspace,
        nonce,
      } => {
        w.u8(1)?;
        w.u16_be(*version)?;
        subspace.encode(w)?;
        w.buf(nonce)
      }
      Self::HandshakeReq {
        version,
        subspace,
        client_nonce,
        proof,
        scope_prefix,
        mode,
        conflict_policy,
      } => {
        w.u8(2)?;
        w.u16_be(*version)?;
        subspace.encode(w)?;
        w.buf(client_nonce)?;
        proof.as_slice().encode(w)?;
        scope_prefix.encode(w)?;
        mode.encode(w)?;
        conflict_policy.encode(w)
      }
      Self::HandshakeAck {
        accepted,
        server_subspace,
        server_proof,
        seed_policy,
        reason,
      } => {
        w.u8(3)?;
        w.bool(*accepted)?;
        server_subspace.encode(w)?;
        server_proof.as_slice().encode(w)?;
        seed_policy.encode(w)?;
        reason.encode(w)
      }
      Self::Subscribe {
        area,
        mode,
        epoch,
        rule_li,
      } => {
        w.u8(4)?;
        encode_area(area, w)?;
        mode.encode(w)?;
        w.u64_be(*epoch)?;
        encode_vec(rule_li, w)
      }
      Self::RbsrRangeReq {
        req_id,
        slice,
        summary,
      } => {
        w.u8(5)?;
        w.u32_be(*req_id)?;
        slice.encode(w)?;
        summary.encode(w)
      }
      Self::RbsrRangeResp {
        req_id,
        matched,
        subslice_li,
      } => {
        w.u8(6)?;
        w.u32_be(*req_id)?;
        w.bool(*matched)?;
        encode_subslice_li(subslice_li, w)
      }
      Self::ManifestBatch {
        batch_id,
        is_last,
        comp_type,
        payload,
      } => {
        w.u8(7)?;
        w.u32_be(*batch_id)?;
        w.bool(*is_last)?;
        w.u8(*comp_type)?;
        encode_bytes(payload, w)
      }
      Self::GetSig {
        req_id,
        file_id,
        expected_root,
      } => {
        w.u8(8)?;
        w.u32_be(*req_id)?;
        w.u32_be(*file_id)?;
        expected_root.encode(w)
      }
      Self::ChunkSig {
        req_id,
        file_id,
        root_digest,
        chunk_avg_len,
        comp_type,
        payload,
      } => {
        w.u8(9)?;
        w.u32_be(*req_id)?;
        w.u32_be(*file_id)?;
        root_digest.encode(w)?;
        w.u32_be(*chunk_avg_len)?;
        w.u8(*comp_type)?;
        encode_bytes(payload, w)
      }
      Self::ChunkNeed {
        req_id,
        file_id,
        expected_root,
        stream_class,
        retry,
        selection,
      } => {
        w.u8(10)?;
        w.u32_be(*req_id)?;
        w.u32_be(*file_id)?;
        expected_root.encode(w)?;
        stream_class.encode(w)?;
        w.bool(*retry)?;
        selection.encode(w)
      }
      Self::PackNeed {
        req_id,
        stream_class,
        item_li,
      } => {
        w.u8(14)?;
        w.u32_be(*req_id)?;
        stream_class.encode(w)?;
        w.varint(item_li.len() as u64)?;
        for (file_id, expected_root) in item_li {
          w.u32_be(*file_id)?;
          expected_root.encode(w)?;
        }
        Ok(())
      }
      Self::DataFrame {
        req_id,
        file_id,
        chunk_index,
        offset,
        raw_len,
        chunk_digest,
        comp_type,
        payload,
      } => {
        w.u8(11)?;
        w.u32_be(*req_id)?;
        w.u32_be(*file_id)?;
        w.u32_be(*chunk_index)?;
        w.u64_be(*offset)?;
        w.u32_be(*raw_len)?;
        w.buf(chunk_digest)?;
        w.u8(*comp_type)?;
        encode_bytes(payload, w)
      }
      Self::PackBatchFrame {
        batch_id,
        comp_type,
        raw_len,
        payload,
      } => {
        w.u8(12)?;
        w.u32_be(*batch_id)?;
        w.u8(*comp_type)?;
        w.u32_be(*raw_len)?;
        encode_bytes(payload, w)
      }
      Self::Tombstone(meta) => {
        w.u8(13)?;
        meta.encode(w)
      }
      Self::NotifyDelta {
        epoch,
        upsert_li,
        tombstone_li,
      } => {
        w.u8(15)?;
        w.u64_be(*epoch)?;
        encode_vec(upsert_li, w)?;
        encode_vec(tombstone_li, w)
      }
      Self::TransferCc {
        req_id,
        stream_class,
      } => {
        w.u8(16)?;
        w.u32_be(*req_id)?;
        stream_class.encode(w)
      }
      Self::Done {
        epoch,
        root_digest,
        logical_byte_cnt,
        file_cnt,
      } => {
        w.u8(17)?;
        w.u64_be(*epoch)?;
        root_digest.encode(w)?;
        w.u64_be(*logical_byte_cnt)?;
        w.u64_be(*file_cnt)
      }
      Self::ErrorMsg { code, message } => {
        w.u8(18)?;
        w.u16_be(*code)?;
        message.encode(w)
      }
    }
  }
}
