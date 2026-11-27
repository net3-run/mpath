use crc32fast::Hasher;
use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer};

use crate::error::{Error, Result};

/// Fixed 32-byte wire footprint for punch probe packets.
pub const PUNCH_PKT_LEN: usize = 32;
/// Magic header `"MPNH"` (`0x4D` first byte stays disjoint from STUN `0x00..=0x03`,
/// overlay header `0x80`, and `mpath-core` `0x90..=0x9F`).
pub const PUNCH_MAGIC: u32 = 0x4D50_4E48;
const PUNCH_VERSION: u8 = 1;

/// Direction role of a hole-punch verification datagram.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PunchProbeKind {
  Ping = 1,
  Pong = 2,
}

impl PunchProbeKind {
  #[must_use]
  pub const fn from_u8(raw: u8) -> Option<Self> {
    match raw {
      1 => Some(Self::Ping),
      2 => Some(Self::Pong),
      _ => None,
    }
  }
}

/// 32-byte checksummed UDP/TCP hole-punch probe used prior to session handoff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PunchPacket {
  pub kind: PunchProbeKind,
  pub flag: u16,
  pub session_token: u64,
  pub sender_nonce: u64,
  pub seq: u32,
}

impl PunchPacket {
  #[must_use]
  pub const fn ping(session_token: u64, sender_nonce: u64, seq: u32) -> Self {
    Self {
      kind: PunchProbeKind::Ping,
      flag: 0,
      session_token,
      sender_nonce,
      seq,
    }
  }

  #[must_use]
  pub const fn pong(&self, local_nonce: u64) -> Self {
    Self {
      kind: PunchProbeKind::Pong,
      flag: self.flag,
      session_token: self.session_token,
      sender_nonce: local_nonce,
      seq: self.seq,
    }
  }

  /// Serializes this 32-byte probe into `buf`, appending the trailing CRC32 checksum.
  pub fn encode_to(&self, buf: &mut [u8]) -> Result<usize> {
    let mut w = Writer::new(buf);
    self.encode(&mut w)?;
    Ok(w.position())
  }

  /// Decodes and validates a 32-byte probe packet.
  pub fn decode_verify(buf: &[u8]) -> Result<Self> {
    if buf.len() < PUNCH_PKT_LEN {
      return Err(Error::Codec(CodecError::Truncated));
    }
    let slice = &buf[..PUNCH_PKT_LEN];
    let magic = u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]);
    if magic != PUNCH_MAGIC || slice[4] != PUNCH_VERSION {
      return Err(Error::PacketMagic);
    }
    let mut h = Hasher::new();
    h.update(&slice[..28]);
    let expected = h.finalize();
    let got = u32::from_be_bytes([slice[28], slice[29], slice[30], slice[31]]);
    if got != expected {
      return Err(Error::PacketChecksum);
    }
    let mut r = Reader::new(&slice[5..]);
    let kind = PunchProbeKind::from_u8(r.u8()?).ok_or(Error::Codec(CodecError::Enum))?;
    let flag = r.u16_be()?;
    let session_token = r.u64_be()?;
    let sender_nonce = r.u64_be()?;
    let seq = r.u32_be()?;
    Ok(Self {
      kind,
      flag,
      session_token,
      sender_nonce,
      seq,
    })
  }
}

impl Encode for PunchPacket {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    let start = w.position();
    w.u32_be(PUNCH_MAGIC)?;
    w.u8(PUNCH_VERSION)?;
    w.u8(self.kind as u8)?;
    w.u16_be(self.flag)?;
    w.u64_be(self.session_token)?;
    w.u64_be(self.sender_nonce)?;
    w.u32_be(self.seq)?;
    let mut h = Hasher::new();
    h.update(&w.as_slice()[start..start + 28]);
    w.u32_be(h.finalize())
  }
}

impl<'de> Decode<'de> for PunchPacket {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let slice = r.take(PUNCH_PKT_LEN)?;
    Self::decode_verify(slice).map_err(|err| match err {
      Error::PacketChecksum | Error::PacketMagic => CodecError::Enum,
      Error::Codec(ce) => ce,
      _ => CodecError::Truncated,
    })
  }
}
