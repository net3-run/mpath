use bytes::Bytes;
use mpath_codec::{Decode, Error as CodecError, Reader, Result as CodecResult};
use mpath_core::StreamClass;

use crate::{
  Error, Result,
  auth::SeedPolicy,
  model::{
    Area, AreaSlice, Path, PayloadDigest, SubspaceId, Summary, Timestamp, decode_bytes, decode_vec,
  },
  proto::{
    frame::SyncFrame,
    types::{ChunkSelection, ConflictPolicy, SyncMode, TombstoneMeta},
  },
};

fn decode_bytes_owned(r: &mut Reader<'_>, owner: &Bytes) -> CodecResult<Bytes> {
  let len = usize::try_from(r.varint()?).map_err(|_| CodecError::Truncated)?;
  let start = r.position();
  r.skip(len)?;
  Ok(owner.slice(start..start + len))
}

fn decode_pack_need_li(r: &mut Reader<'_>) -> CodecResult<Vec<(u32, PayloadDigest)>> {
  let n = usize::try_from(r.varint()?).map_err(|_| CodecError::Truncated)?;
  if n > r.remaining() / 36 {
    return Err(CodecError::Truncated);
  }
  let mut out = Vec::with_capacity(n);
  for _ in 0..n {
    let file_id = r.u32_be()?;
    let expected_root = PayloadDigest::decode(r)?;
    out.push((file_id, expected_root));
  }
  Ok(out)
}

fn decode_area(r: &mut Reader<'_>) -> CodecResult<Area> {
  let subspace_start = SubspaceId::decode(r)?;
  let subspace_end = SubspaceId::decode(r)?;
  let path_prefix = Path::decode(r)?;
  let time_start = Timestamp::decode(r)?;
  let time_end = Timestamp::decode(r)?;
  Area::new(
    subspace_start,
    subspace_end,
    path_prefix,
    time_start,
    time_end,
  )
  .map_err(|_| CodecError::Enum)
}

impl<'de> Decode<'de> for SyncFrame {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    match r.u8()? {
      1 => Ok(Self::AuthChallenge {
        version: r.u16_be()?,
        subspace: SubspaceId::decode(r)?,
        nonce: r.array()?,
      }),
      2 => Ok(Self::HandshakeReq {
        version: r.u16_be()?,
        subspace: SubspaceId::decode(r)?,
        client_nonce: r.array()?,
        proof: <&[u8]>::decode(r)?.to_vec(),
        scope_prefix: Path::decode(r)?,
        mode: SyncMode::decode(r)?,
        conflict_policy: ConflictPolicy::decode(r)?,
      }),
      3 => Ok(Self::HandshakeAck {
        accepted: r.bool()?,
        server_subspace: SubspaceId::decode(r)?,
        server_proof: <&[u8]>::decode(r)?.to_vec(),
        seed_policy: SeedPolicy::decode(r)?,
        reason: String::decode(r)?,
      }),
      4 => Ok(Self::Subscribe {
        area: decode_area(r)?,
        mode: SyncMode::decode(r)?,
        epoch: r.u64_be()?,
        rule_li: decode_vec(r)?,
      }),
      5 => Ok(Self::RbsrRangeReq {
        req_id: r.u32_be()?,
        slice: AreaSlice::decode(r)?,
        summary: Summary::decode(r)?,
      }),
      6 => Ok(Self::RbsrRangeResp {
        req_id: r.u32_be()?,
        matched: r.bool()?,
        subslice_li: decode_vec(r)?,
      }),
      7 => Ok(Self::ManifestBatch {
        batch_id: r.u32_be()?,
        is_last: r.bool()?,
        comp_type: r.u8()?,
        payload: decode_bytes(r)?,
      }),
      8 => Ok(Self::GetSig {
        req_id: r.u32_be()?,
        file_id: r.u32_be()?,
        expected_root: PayloadDigest::decode(r)?,
      }),
      9 => Ok(Self::ChunkSig {
        req_id: r.u32_be()?,
        file_id: r.u32_be()?,
        root_digest: PayloadDigest::decode(r)?,
        chunk_avg_len: r.u32_be()?,
        comp_type: r.u8()?,
        payload: decode_bytes(r)?,
      }),
      10 => Ok(Self::ChunkNeed {
        req_id: r.u32_be()?,
        file_id: r.u32_be()?,
        expected_root: PayloadDigest::decode(r)?,
        stream_class: StreamClass::decode(r)?,
        retry: r.bool()?,
        selection: ChunkSelection::decode(r)?,
      }),
      14 => Ok(Self::PackNeed {
        req_id: r.u32_be()?,
        stream_class: StreamClass::decode(r)?,
        item_li: decode_pack_need_li(r)?,
      }),
      11 => Ok(Self::DataFrame {
        req_id: r.u32_be()?,
        file_id: r.u32_be()?,
        chunk_index: r.u32_be()?,
        offset: r.u64_be()?,
        raw_len: r.u32_be()?,
        chunk_digest: r.array()?,
        comp_type: r.u8()?,
        payload: decode_bytes(r)?,
      }),
      12 => Ok(Self::PackBatchFrame {
        batch_id: r.u32_be()?,
        comp_type: r.u8()?,
        raw_len: r.u32_be()?,
        payload: decode_bytes(r)?,
      }),
      13 => Ok(Self::Tombstone(TombstoneMeta::decode(r)?)),
      15 => Ok(Self::NotifyDelta {
        epoch: r.u64_be()?,
        upsert_li: decode_vec(r)?,
        tombstone_li: decode_vec(r)?,
      }),
      16 => Ok(Self::TransferCc {
        req_id: r.u32_be()?,
        stream_class: StreamClass::decode(r)?,
      }),
      17 => Ok(Self::Done {
        epoch: r.u64_be()?,
        root_digest: PayloadDigest::decode(r)?,
        logical_byte_cnt: r.u64_be()?,
        file_cnt: r.u64_be()?,
      }),
      18 => Ok(Self::ErrorMsg {
        code: r.u16_be()?,
        message: String::decode(r)?,
      }),
      _ => Err(CodecError::Enum),
    }
  }
}

impl SyncFrame {
  /// Decodes a complete [`SyncFrame`] from an owned body buffer, slicing bulk
  /// payloads zero-copy directly out of `body`.
  pub fn decode_owned(body: Bytes) -> Result<Self> {
    let mut r = Reader::new(&body);
    let tag = *body.first().ok_or(CodecError::Truncated)?;
    let frame = match tag {
      7 => {
        r.skip(1)?;
        Self::ManifestBatch {
          batch_id: r.u32_be()?,
          is_last: r.bool()?,
          comp_type: r.u8()?,
          payload: decode_bytes_owned(&mut r, &body)?,
        }
      }
      9 => {
        r.skip(1)?;
        Self::ChunkSig {
          req_id: r.u32_be()?,
          file_id: r.u32_be()?,
          root_digest: PayloadDigest::decode(&mut r)?,
          chunk_avg_len: r.u32_be()?,
          comp_type: r.u8()?,
          payload: decode_bytes_owned(&mut r, &body)?,
        }
      }
      11 => {
        r.skip(1)?;
        Self::DataFrame {
          req_id: r.u32_be()?,
          file_id: r.u32_be()?,
          chunk_index: r.u32_be()?,
          offset: r.u64_be()?,
          raw_len: r.u32_be()?,
          chunk_digest: r.array()?,
          comp_type: r.u8()?,
          payload: decode_bytes_owned(&mut r, &body)?,
        }
      }
      12 => {
        r.skip(1)?;
        Self::PackBatchFrame {
          batch_id: r.u32_be()?,
          comp_type: r.u8()?,
          raw_len: r.u32_be()?,
          payload: decode_bytes_owned(&mut r, &body)?,
        }
      }
      _ => Self::decode(&mut r)?,
    };
    if !r.is_empty() {
      return Err(Error::TrailingBytes);
    }
    Ok(frame)
  }
}
