use bytes::Bytes;
use mpath_cc::PktRateState;
use mpath_codec::Writer;

use super::INLINE_SKIP_LEN;
use crate::{
  class::StreamClass,
  error::Result,
  wire::{DATA_HEAD_LEN, DataFrame, DataHead, PacketKind, SkipSeq, TAG_SKIP_SEQ},
};

/// Bit flags packed into [`SentPacket::flags`].
const PKT_TAIL_CLONE: u8 = 1 << 0;
const PKT_HANDSHAKE: u8 = 1 << 1;
const PKT_SEQ_REUSED: u8 = 1 << 2;
const PKT_DEADLINE_CLONED: u8 = 1 << 3;
const PKT_UNRELIABLE: u8 = 1 << 4;
const PKT_APP_LIMITED: u8 = 1 << 5;

/// Zero-copy representation of an in-flight packet body, avoiding per-packet heap
/// payload copies on transmission and retransmission.
#[derive(Clone, Debug)]
pub enum SentBody {
  Data {
    stream_id: u32,
    msg_seq: u32,
    frag_offset: u32,
    msg_len: u32,
    flags: u8,
    skip_slot: u8,
    skip_seq: u32,
    has_skip: bool,
    payload: Bytes,
  },
  Raw(Bytes),
}

impl SentBody {
  /// Exact serialized body length in bytes (excluding the 11-byte packet header).
  #[must_use]
  #[inline]
  pub fn wire_len(&self) -> usize {
    match self {
      Self::Data {
        payload, has_skip, ..
      } => 1 + DATA_HEAD_LEN + payload.len() + usize::from(*has_skip) * INLINE_SKIP_LEN,
      Self::Raw(bytes) => bytes.len(),
    }
  }

  /// Encodes the frame body directly into `w` in one pass.
  pub fn encode_into(&self, w: &mut Writer<'_>) -> Result<()> {
    match self {
      Self::Data {
        stream_id,
        msg_seq,
        frag_offset,
        msg_len,
        flags,
        skip_slot,
        skip_seq,
        has_skip,
        payload,
      } => {
        w.u8(PacketKind::Data.to_u8())?;
        DataFrame::encode_fields(
          w,
          DataHead {
            stream_id: *stream_id,
            msg_seq: *msg_seq,
            frag_offset: *frag_offset,
            msg_len: *msg_len,
            flags: *flags,
          },
          payload,
        )?;
        if *has_skip {
          w.u8(TAG_SKIP_SEQ)?;
          SkipSeq {
            slot: *skip_slot,
            seq: *skip_seq,
          }
          .encode(w)?;
        }
        Ok(())
      }
      Self::Raw(bytes) => Ok(w.buf(bytes)?),
    }
  }

  /// Attaches an inline `SkipSeq` for zero-copy cross-path repair, returning any displaced prior skip.
  #[must_use]
  pub fn with_skip(&self, skip: SkipSeq) -> (Self, Option<SkipSeq>) {
    match self {
      Self::Data {
        stream_id,
        msg_seq,
        frag_offset,
        msg_len,
        flags,
        skip_slot,
        skip_seq,
        has_skip,
        payload,
      } => {
        let prev = (*has_skip).then_some(SkipSeq {
          slot: *skip_slot,
          seq: *skip_seq,
        });
        (
          Self::Data {
            stream_id: *stream_id,
            msg_seq: *msg_seq,
            frag_offset: *frag_offset,
            msg_len: *msg_len,
            flags: *flags,
            skip_slot: skip.slot,
            skip_seq: skip.seq,
            has_skip: true,
            payload: payload.clone(),
          },
          prev,
        )
      }
      Self::Raw(bytes) => (Self::Raw(bytes.clone()), Some(skip)),
    }
  }
}

/// Compact metadata for one in-flight wire packet (<= 104 B).
#[derive(Clone, Debug)]
pub struct SentPacket {
  pub sent_ns: u64,
  pub rate_delivered: u64,
  pub body: SentBody,
  pub rate_first_sent_delta_us: u32,
  pub rate_delivered_delta_us: u32,
  retire_seq: u32,
  pub size: u16,
  retire_slot: u8,
  /// Frame kind of the retained body (Data, Hello, Ping...).
  pub kind: PacketKind,
  /// Lane the bytes were budgeted against.
  pub class: StreamClass,
  pub nack_cnt: u8,
  /// Transmission count; zero means the next RTT sample is clean (Karn).
  pub reinject: u8,
  flags: u8,
}

impl SentPacket {
  #[must_use]
  pub const fn new(
    kind: PacketKind,
    class: StreamClass,
    size: u16,
    body: SentBody,
    sent_ns: u64,
  ) -> Self {
    Self {
      sent_ns,
      rate_delivered: 0,
      body,
      rate_first_sent_delta_us: 0,
      rate_delivered_delta_us: 0,
      retire_seq: 0,
      size,
      retire_slot: u8::MAX,
      kind,
      class,
      nack_cnt: 0,
      reinject: 0,
      flags: 0,
    }
  }

  /// Original wire seq on `slot` this copy retired, if any.
  #[must_use]
  #[inline]
  pub const fn retire_skip(&self) -> Option<SkipSeq> {
    if self.retire_slot == u8::MAX {
      None
    } else {
      Some(SkipSeq {
        slot: self.retire_slot,
        seq: self.retire_seq,
      })
    }
  }

  /// Attaches delivery-rate estimator baseline captured at send time.
  #[must_use]
  #[inline]
  pub const fn with_rate(mut self, st: PktRateState) -> Self {
    self.rate_delivered = st.delivered;
    self.rate_first_sent_delta_us = st.first_sent_delta_us;
    self.rate_delivered_delta_us = st.delivered_delta_us;
    if st.app_limited {
      self.flags |= PKT_APP_LIMITED;
    } else {
      self.flags &= !PKT_APP_LIMITED;
    }
    self
  }

  /// Reconstructs the delivery-rate snapshot carried by this packet.
  #[must_use]
  #[inline]
  pub const fn rate_state(&self) -> PktRateState {
    PktRateState {
      delivered: self.rate_delivered,
      first_sent_delta_us: self.rate_first_sent_delta_us,
      delivered_delta_us: self.rate_delivered_delta_us,
      app_limited: (self.flags & PKT_APP_LIMITED) != 0,
    }
  }

  #[must_use]
  #[inline]
  pub const fn with_reinject(mut self, reinject: u8, seq_reused: bool) -> Self {
    self.reinject = reinject;
    if seq_reused {
      self.flags |= PKT_SEQ_REUSED;
    }
    self
  }

  #[must_use]
  #[inline]
  pub const fn with_tail_clone(mut self, retire_skip: SkipSeq) -> Self {
    self.retire_slot = retire_skip.slot;
    self.retire_seq = retire_skip.seq;
    self.flags |= PKT_TAIL_CLONE;
    self
  }

  #[must_use]
  #[inline]
  pub const fn with_handshake(mut self) -> Self {
    self.flags |= PKT_HANDSHAKE;
    self
  }

  #[must_use]
  #[inline]
  pub const fn with_unreliable(mut self) -> Self {
    self.flags |= PKT_UNRELIABLE;
    self
  }

  #[must_use]
  #[inline]
  pub const fn is_tail_clone(&self) -> bool {
    (self.flags & PKT_TAIL_CLONE) != 0
  }

  #[must_use]
  #[inline]
  pub const fn is_handshake(&self) -> bool {
    (self.flags & PKT_HANDSHAKE) != 0
  }

  #[must_use]
  #[inline]
  pub const fn is_unreliable(&self) -> bool {
    (self.flags & PKT_UNRELIABLE) != 0
  }

  #[must_use]
  #[inline]
  pub const fn is_seq_reused(&self) -> bool {
    (self.flags & PKT_SEQ_REUSED) != 0
  }

  #[must_use]
  #[inline]
  pub const fn is_deadline_cloned(&self) -> bool {
    (self.flags & PKT_DEADLINE_CLONED) != 0
  }

  #[inline]
  pub const fn mark_deadline_cloned(&mut self) {
    self.flags |= PKT_DEADLINE_CLONED;
  }
}
