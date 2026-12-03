use std::ops::RangeInclusive;

use mpath_codec::{
  Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer, decode_exact,
  encode_vec_uninit,
};

use crate::error::{Error, Result};

/// Maximum encoded payload carried inside one control message.
pub const MAX_MSG_PAYLOAD: usize = 64 * 1024;
const PAYLOAD_INIT_CAP: usize = 256;

/// Session handshake and multipath metadata negotiation namespace.
pub const NS_SESSION: RangeInclusive<u16> = 0x0000..=0x00FF;
/// Punch profile exchange and simultaneous-open glare coordination namespace.
pub const NS_PUNCH: RangeInclusive<u16> = 0x0100..=0x01FF;
/// Cone UDP multi-port hole-punch signaling namespace.
pub const NS_PUNCH_CONE: RangeInclusive<u16> = 0x0200..=0x02FF;
/// Symmetric NAT stride prediction and socket-array scan namespace.
pub const NS_PUNCH_SYM: RangeInclusive<u16> = 0x0300..=0x03FF;
/// TCP simultaneous-open coordination namespace.
pub const NS_PUNCH_TCP: RangeInclusive<u16> = 0x0400..=0x04FF;
/// Application custom signaling extension namespace.
pub const NS_CUSTOM: RangeInclusive<u16> = 0x8000..=0xFFFF;

/// Wire envelope routed purely by numeric `kind` and correlated via `req_id`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlMsg {
  pub kind: u16,
  pub req_id: u32,
  pub payload: Vec<u8>,
}

impl ControlMsg {
  #[must_use]
  pub fn new(kind: u16, req_id: u32, payload: Vec<u8>) -> Self {
    Self {
      kind,
      req_id,
      payload,
    }
  }

  /// True when `kind` falls within the given protocol namespace range.
  #[must_use]
  pub fn in_namespace(&self, range: &RangeInclusive<u16>) -> bool {
    range.contains(&self.kind)
  }
}

impl Encode for ControlMsg {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u16_be(self.kind)?;
    w.u32_be(self.req_id)?;
    encode_bounded_bytes(w, &self.payload, MAX_MSG_PAYLOAD)
  }
}

impl<'de> Decode<'de> for ControlMsg {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let kind = r.u16_be()?;
    let req_id = r.u32_be()?;
    let payload = decode_bounded_bytes(r, MAX_MSG_PAYLOAD)?;
    Ok(Self {
      kind,
      req_id,
      payload,
    })
  }
}

#[inline]
pub(crate) fn encode_bounded_bytes(
  w: &mut Writer<'_>,
  bytes: &[u8],
  max_len: usize,
) -> CodecResult<()> {
  if bytes.len() > max_len {
    return Err(CodecError::BufferFull);
  }
  bytes.encode(w)
}

#[inline]
pub(crate) fn decode_bounded_bytes(r: &mut Reader<'_>, max_len: usize) -> CodecResult<Vec<u8>> {
  let raw_len = r.varint()?;
  let len = usize::try_from(raw_len).map_err(|_| CodecError::Truncated)?;
  if len > max_len {
    return Err(CodecError::Truncated);
  }
  Ok(r.take(len)?.to_vec())
}

/// Encodes any `Encode` type directly into a sized `Vec<u8>` capped at [`MAX_MSG_PAYLOAD`].
pub fn encode_payload_vec<T: Encode>(value: &T) -> Result<Vec<u8>> {
  let mut cap = PAYLOAD_INIT_CAP;
  loop {
    let mut overflow = false;
    match encode_vec_uninit(cap, |w| {
      let res = value.encode(w);
      overflow = w.is_overflow();
      res
    }) {
      Ok(buf) if buf.len() <= MAX_MSG_PAYLOAD => return Ok(buf),
      Ok(_) => return Err(Error::TooLarge),
      Err(CodecError::BufferFull) if overflow && cap < MAX_MSG_PAYLOAD => {
        cap = (cap * 2).min(MAX_MSG_PAYLOAD);
      }
      Err(CodecError::BufferFull) if overflow => return Err(Error::TooLarge),
      Err(err) => return Err(err.into()),
    }
  }
}

/// Decodes a complete control message payload, rejecting trailing bytes.
pub fn decode_payload<'de, T: Decode<'de>>(payload: &'de [u8]) -> Result<T> {
  Ok(decode_exact(payload)?)
}
