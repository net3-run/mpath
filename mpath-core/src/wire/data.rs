use bytes::Bytes;
use mpath_codec::{Reader, Writer};

use crate::error::{Error, Result};

/// `stream_id + msg_seq + frag_offset + msg_len + payload_len + flags`
/// header size.
pub const DATA_HEAD_LEN: usize = 4 + 4 + 4 + 4 + 2 + 1;

/// Bit 0: this frame carries the final byte of its message.
pub const FLAG_FIN: u8 = 1 << 0;
/// Bit 1: expedite scheduling (hint only; priority still comes from class).
pub const FLAG_URGENT: u8 = 1 << 1;
/// Bit 2: the stream allows block-level out-of-order delivery; complete
/// blocks are handed up the moment their last fragment lands, bypassing any
/// earlier-hole head-of-line blocking.
pub const FLAG_UNORDERED_OK: u8 = 1 << 2;

/// One slice of a stream message: a block identified by `msg_seq`, split into
/// `frag_offset`-addressed fragments. A block is complete when a `FIN`
/// fragment fixes `total = frag_offset + payload_len` and the received
/// segments cover `[0, total)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataFrame {
  pub stream_id: u32,
  /// Logical block sequence inside the stream.
  pub msg_seq: u32,
  /// Byte offset of `payload` inside the block.
  pub frag_offset: u32,
  /// Total block length, carried by every fragment so any fragment loss
  /// still leaves the receiver a deterministic completion boundary.
  pub msg_len: u32,
  pub flags: u8,
  pub payload: Bytes,
}

/// Fixed metadata fields of a [`DataFrame`].
#[derive(Clone, Copy)]
pub(crate) struct DataHead {
  pub stream_id: u32,
  pub msg_seq: u32,
  pub frag_offset: u32,
  pub msg_len: u32,
  pub flags: u8,
}

impl DataFrame {
  /// Payload size budget check before encoding into a datagram.
  #[must_use]
  pub const fn fits(payload_len: usize, budget: usize) -> bool {
    payload_len <= u16::MAX as usize && DATA_HEAD_LEN + payload_len <= budget
  }

  #[must_use]
  pub const fn total(&self) -> u32 {
    self.frag_offset.saturating_add(self.payload.len() as u32)
  }

  #[must_use]
  pub const fn fin(&self) -> bool {
    self.flags & FLAG_FIN != 0
  }

  #[must_use]
  pub const fn unordered_ok(&self) -> bool {
    self.flags & FLAG_UNORDERED_OK != 0
  }

  /// Encodes all data-frame fields (excluding the leading `TAG_DATA` byte).
  pub(crate) fn encode_fields(w: &mut Writer<'_>, head: DataHead, payload: &[u8]) -> Result<()> {
    let len = u16::try_from(payload.len()).map_err(|_| Error::Frame)?;
    w.u32_be(head.stream_id)?;
    w.u32_be(head.msg_seq)?;
    w.u32_be(head.frag_offset)?;
    w.u32_be(head.msg_len)?;
    w.u16_be(len)?;
    w.u8(head.flags)?;
    w.buf(payload)?;
    Ok(())
  }

  fn decode_head(r: &mut Reader<'_>) -> Result<(DataHead, usize)> {
    let stream_id = r.u32_be()?;
    let msg_seq = r.u32_be()?;
    let frag_offset = r.u32_be()?;
    let msg_len = r.u32_be()?;
    let len = usize::from(r.u16_be()?);
    let flags = r.u8()?;
    if flags & !(FLAG_FIN | FLAG_URGENT | FLAG_UNORDERED_OK) != 0 {
      return Err(Error::Frame);
    }
    Ok((
      DataHead {
        stream_id,
        msg_seq,
        frag_offset,
        msg_len,
        flags,
      },
      len,
    ))
  }

  pub fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    Self::encode_fields(
      w,
      DataHead {
        stream_id: self.stream_id,
        msg_seq: self.msg_seq,
        frag_offset: self.frag_offset,
        msg_len: self.msg_len,
        flags: self.flags,
      },
      &self.payload,
    )
  }

  pub fn decode(r: &mut Reader<'_>) -> Result<Self> {
    let (head, len) = Self::decode_head(r)?;
    let payload = Bytes::copy_from_slice(r.take(len)?);
    Ok(Self {
      stream_id: head.stream_id,
      msg_seq: head.msg_seq,
      frag_offset: head.frag_offset,
      msg_len: head.msg_len,
      flags: head.flags,
      payload,
    })
  }

  /// Zero-copy decode slicing payload directly out of a caller-owned `Bytes` datagram.
  pub fn decode_bytes(r: &mut Reader<'_>, raw: &Bytes) -> Result<Self> {
    let (head, len) = Self::decode_head(r)?;
    let start = r.position();
    r.skip(len)?;
    let payload = raw.slice(start..start + len);
    Ok(Self {
      stream_id: head.stream_id,
      msg_seq: head.msg_seq,
      frag_offset: head.frag_offset,
      msg_len: head.msg_len,
      flags: head.flags,
      payload,
    })
  }
}
