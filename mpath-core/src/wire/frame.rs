use std::mem::size_of;

use bytes::Bytes;
use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::LinkAddr;

use crate::{
  error::{Error, Result},
  fec::FecParityFrame,
  wire::{
    ack::AckFrame,
    ctrl::{CloseReason, PathProbe, SkipSeq},
    data::DataFrame,
    head::{Header, PacketKind},
    hello::{Hello, HelloAck},
  },
};

/// Largest frame tag; guards against accidental protocol drift.
pub const FRAME_TAG_MAX: u8 = 13;
/// High bit of `Frame::Ping(ts)` distinguishing a Ping echo (Pong) from a fresh probe.
pub const PING_ECHO_BIT: u32 = 1u32 << 31;

// `DataFrame` (56 B) is the widest inline variant on the hot path, so the
// enum floor is one 64 B cache line. Boxing the 104 B parity frame and the
// 72 B handshake ACK keeps FEC and control headers off every value copy.
const _: () = assert!(size_of::<Frame>() <= 64);

/// One protocol frame. Frames combine freely inside a single datagram:
/// control and data piggyback to cut per-packet overhead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
  Hello(Hello),
  HelloAck(Box<HelloAck>),
  Data(DataFrame),
  Ack(Box<AckFrame>),
  PathProbe(PathProbe),
  /// Echoed challenge token.
  PathProbeAck(u64),
  /// Peer receive-window credit announcement.
  WindowUpdate(u64),
  /// Keepalive carrying a truncated timestamp; answered with an echo.
  Ping(u32),
  /// Announces that `seq` on `slot` was repaired cross-path and will never
  /// arrive in that path's seq space; the receiver's `una` jumps over it.
  SkipSeq(SkipSeq),
  Close(CloseReason),
  /// Server-observed reflexive client address for direct external-IP discovery.
  ObservedAddr(LinkAddr),
  /// Unreliable low-latency application datagram (acked for RTT/loss, never retransmitted).
  Datagram(Bytes),
  /// Systematic RS GF(256) parity packet for 0-RTT erasure recovery.
  FecParity(Box<FecParityFrame>),
}

impl Frame {
  #[must_use]
  pub const fn tag(&self) -> u8 {
    match self {
      Self::Hello(_) => 1,
      Self::HelloAck(_) => 2,
      Self::Data(_) => 3,
      Self::Ack(_) => 4,
      Self::PathProbe(_) => 5,
      Self::PathProbeAck(_) => 6,
      Self::WindowUpdate(_) => 7,
      Self::Ping(_) => 8,
      Self::SkipSeq(_) => 10,
      Self::Close(_) => 9,
      Self::ObservedAddr(_) => 11,
      Self::Datagram(_) => 12,
      Self::FecParity(_) => 13,
    }
  }

  #[must_use]
  pub const fn ack_eliciting(&self) -> bool {
    !matches!(
      self,
      Self::Ack(_) | Self::PathProbeAck(_) | Self::ObservedAddr(_) | Self::FecParity(_)
    )
  }

  pub fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    w.u8(self.tag())?;
    match self {
      Self::Hello(frame) => frame.encode(w),
      Self::HelloAck(frame) => frame.encode(w),
      Self::Data(frame) => frame.encode(w),
      Self::Ack(frame) => frame.encode(w),
      Self::PathProbe(frame) => frame.encode(w),
      Self::PathProbeAck(token) => {
        w.u64_be(*token)?;
        Ok(())
      }
      Self::WindowUpdate(wnd) => {
        w.u64_be(*wnd)?;
        Ok(())
      }
      Self::Ping(ts_us) => {
        w.u32_be(*ts_us)?;
        Ok(())
      }
      Self::SkipSeq(skip) => skip.encode(w),
      Self::Close(reason) => {
        w.u8(reason.to_u8())?;
        Ok(())
      }
      Self::ObservedAddr(addr) => {
        addr.encode(w)?;
        Ok(())
      }
      Self::Datagram(payload) => {
        let len = u16::try_from(payload.len()).map_err(|_| Error::Frame)?;
        w.u16_be(len)?;
        w.buf(payload)?;
        Ok(())
      }
      Self::FecParity(parity) => parity.encode(w),
    }
  }

  /// Decodes one frame with its tag. `kind` is the header packet kind; a
  /// mismatching frame tag is rejected so header and body stay consistent.
  pub fn decode(kind: PacketKind, r: &mut Reader<'_>) -> Result<Self> {
    let tag = r.u8()?;
    if tag != kind.to_u8() {
      return Err(Error::Frame);
    }
    Self::decode_tagged(tag, r)
  }

  /// Tag-agnostic decode used for piggyback scanning.
  pub fn decode_any(r: &mut Reader<'_>) -> Result<Self> {
    let tag = r.u8()?;
    if tag > FRAME_TAG_MAX || tag == 0 {
      return Err(Error::Frame);
    }
    Self::decode_tagged(tag, r)
  }

  fn decode_tagged(tag: u8, r: &mut Reader<'_>) -> Result<Self> {
    Ok(match tag {
      1 => Self::Hello(Hello::decode(r)?),
      2 => Self::HelloAck(Box::new(HelloAck::decode(r)?)),
      3 => Self::Data(DataFrame::decode(r)?),
      4 => Self::Ack(Box::new(AckFrame::decode(r)?)),
      5 => Self::PathProbe(PathProbe::decode(r)?),
      6 => Self::PathProbeAck(r.u64_be()?),
      7 => Self::WindowUpdate(r.u64_be()?),
      8 => Self::Ping(r.u32_be()?),
      9 => {
        let reason = CloseReason::from_u8(r.u8()?).ok_or(Error::Frame)?;
        Self::Close(reason)
      }
      10 => Self::SkipSeq(SkipSeq::decode(r)?),
      11 => Self::ObservedAddr(LinkAddr::decode(r)?),
      12 => {
        let len = usize::from(r.u16_be()?);
        Self::Datagram(Bytes::copy_from_slice(r.take(len)?))
      }
      13 => Self::FecParity(Box::new(FecParityFrame::decode(r)?)),
      _ => return Err(Error::Frame),
    })
  }
}

/// Encodes `frame_li` back to back into `w`.
pub fn encode_frames(w: &mut Writer<'_>, frame_li: &[Frame]) -> Result<()> {
  for frame in frame_li {
    frame.encode(w)?;
  }
  Ok(())
}

/// Decodes every frame of a datagram body. The first frame must match the
/// header packet kind; any following frames may only be piggybacked acks,
/// so control and data still combine freely without ambiguity.
pub fn decode_frames(
  kind: PacketKind,
  r: &mut Reader<'_>,
  frame_li: &mut Vec<Frame>,
) -> Result<()> {
  frame_li.clear();
  let mut first = true;
  while !r.is_empty() {
    let frame = if first {
      Frame::decode(kind, r)?
    } else {
      let frame = Frame::decode_any(r)?;
      if frame.tag() != PacketKind::Ack.to_u8() && frame.tag() != 10 {
        return Err(Error::Frame);
      }
      frame
    };
    frame_li.push(frame);
    first = false;
  }
  Ok(())
}

/// Convenience for single-frame bodies.
pub fn decode_one(kind: PacketKind, body: &[u8]) -> Result<Frame> {
  let mut r = Reader::new(body);
  let frame = Frame::decode(kind, &mut r)?;
  if !r.is_empty() {
    return Err(Error::Frame);
  }
  Ok(frame)
}

/// Encodes header plus frames into `buf`, returning the written length.
pub fn encode_packet(buf: &mut [u8], header: &Header, frame_li: &[Frame]) -> Result<usize> {
  let mut w = Writer::new(buf);
  header.encode(&mut w)?;
  encode_frames(&mut w, frame_li)?;
  Ok(w.position())
}
