use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer};

use crate::error::{Error, Result};

/// Fixed header size: `ver_flags + kind + path_slot + reserved + 3 * u32`.
pub const HEADER_LEN: usize = 16;

/// Version magic in the high nibble of `ver_flags` (`0x90..=0x9F`); orthonal
/// Distinguish mpath control bytes from adjacent protocol headers
/// (`0x80` and STUN `0x00..=0x03`).
pub const VER_MASK: u8 = 0xF0;
pub const VER_VALUE: u8 = 0x90;

/// Bit 0 of `ver_flags`: `ts_us` is meaningful for OWD measurement.
pub const FLAG_HAS_TS: u8 = 1 << 0;
/// Bit 1 of `ver_flags`: packet closes a coalesced batch tail.
pub const FLAG_BATCH_TAIL: u8 = 1 << 1;
/// Bit 2 of `ver_flags`: AEAD-encrypted body (reserved, rejected on decode).
pub const FLAG_ENCRYPTED: u8 = 1 << 2;

/// Frame taxonomy carried in the `pkt_kind` byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PacketKind {
  Hello = 1,
  HelloAck = 2,
  Data = 3,
  Ack = 4,
  PathProbe = 5,
  PathProbeAck = 6,
  WindowUpdate = 7,
  Ping = 8,
  Close = 9,
  ObservedAddr = 11,
  Datagram = 12,
}

impl PacketKind {
  #[must_use]
  #[inline]
  pub const fn from_u8(v: u8) -> Option<Self> {
    match v {
      1 => Some(Self::Hello),
      2 => Some(Self::HelloAck),
      3 => Some(Self::Data),
      4 => Some(Self::Ack),
      5 => Some(Self::PathProbe),
      6 => Some(Self::PathProbeAck),
      7 => Some(Self::WindowUpdate),
      8 => Some(Self::Ping),
      9 => Some(Self::Close),
      11 => Some(Self::ObservedAddr),
      12 => Some(Self::Datagram),
      _ => None,
    }
  }

  #[must_use]
  #[inline]
  pub const fn to_u8(self) -> u8 {
    self as u8
  }
}

impl Encode for PacketKind {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u8(self.to_u8())
  }
}

impl<'de> Decode<'de> for PacketKind {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Self::from_u8(r.u8()?).ok_or(CodecError::Enum)
  }
}

/// 16-byte fixed packet header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
  /// Low-nibble flag bits (`FLAG_*`); the high nibble must be `0x9`.
  pub flags: u8,
  pub kind: PacketKind,
  /// `0..=254` path index hint for probe matching; informational.
  pub path_slot: u8,
  pub reserved: u8,
  /// Session conversation id; `0` on a client `Hello` before assignment.
  pub conv_id: u32,
  /// Monotonic per-path wire packet number.
  pub pkt_seq: u32,
  /// Truncated microsecond monotonic timestamp for RTT/OWD echo.
  pub ts_us: u32,
}

impl Header {
  /// Bare header used as the base of an outgoing packet.
  #[must_use]
  pub const fn new(kind: PacketKind, conv_id: u32, pkt_seq: u32, ts_us: u32) -> Self {
    Self {
      flags: FLAG_HAS_TS,
      kind,
      path_slot: 0,
      reserved: 0,
      conv_id,
      pkt_seq,
      ts_us,
    }
  }

  #[must_use]
  pub const fn with_slot(mut self, slot: u8) -> Self {
    self.path_slot = slot & 0x7F;
    self
  }

  /// Encodes the 16-byte header.
  pub fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    let flags = (self.flags & !VER_MASK) | VER_VALUE;
    w.u8(flags)?;
    w.u8(self.kind.to_u8())?;
    w.u8(self.path_slot & 0x7F)?;
    w.u8(self.reserved)?;
    w.u32_be(self.conv_id)?;
    w.u32_be(self.pkt_seq)?;
    w.u32_be(self.ts_us)?;
    Ok(())
  }

  /// Decodes and validates the magic nibble and reserved flag bits.
  pub fn decode(r: &mut Reader<'_>) -> Result<Self> {
    let flags = r.u8()?;
    if flags & VER_MASK != VER_VALUE {
      return Err(Error::Version);
    }
    let kind = PacketKind::from_u8(r.u8()?).ok_or(Error::Frame)?;
    let path_slot = r.u8()?;
    let reserved = r.u8()?;
    if flags & FLAG_ENCRYPTED != 0 {
      // AEAD framing is a reserved extension; plaintext peers must reject.
      return Err(Error::Frame);
    }
    Ok(Self {
      flags: flags & !VER_MASK,
      kind,
      path_slot: path_slot & 0x7F,
      reserved,
      conv_id: r.u32_be()?,
      pkt_seq: r.u32_be()?,
      ts_us: r.u32_be()?,
    })
  }

  /// Decodes the leading 16-byte fixed header directly from a raw datagram slice.
  pub fn decode_slice(data: &[u8]) -> Result<Self> {
    let mut r = Reader::new(data);
    Self::decode(&mut r)
  }
}

/// True when `a` is inside the `(b, b + 2^31)` half-space of the u32 seq
/// ring, i.e. `a` was generated after `b`.
#[must_use]
#[inline]
pub const fn seq_ahead(a: u32, b: u32) -> bool {
  let half = (a.wrapping_sub(b) as i32) > 0;
  half && (a != b)
}
