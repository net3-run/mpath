use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer};

use crate::msg::{decode_bounded_bytes, encode_bounded_bytes};

/// Maximum encoded peer endpoint address length.
pub const MAX_ENDPOINT_LEN: usize = 1024;

/// Underlying network used to bootstrap the initial control channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EndpointKind {
  Direct,
  Relay,
  Custom(u8),
  Ssh,
}

impl Encode for EndpointKind {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    match *self {
      Self::Direct => w.u8(0),
      Self::Relay => w.u8(1),
      Self::Custom(id) => {
        w.u8(2)?;
        w.u8(id)
      }
      Self::Ssh => w.u8(3),
    }
  }
}

impl<'de> Decode<'de> for EndpointKind {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    match r.u8()? {
      0 => Ok(Self::Direct),
      1 => Ok(Self::Relay),
      2 => Ok(Self::Custom(r.u8()?)),
      3 => Ok(Self::Ssh),
      _ => Err(CodecError::Enum),
    }
  }
}

/// Opaque address identifying a peer on a control-plane transport.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PeerEndpoint {
  pub kind: EndpointKind,
  pub addr: Vec<u8>,
}

impl PeerEndpoint {
  #[must_use]
  pub fn new(kind: EndpointKind, addr: Vec<u8>) -> Self {
    Self { kind, addr }
  }

  #[must_use]
  pub fn direct(addr: &[u8]) -> Self {
    Self::new(EndpointKind::Direct, addr.to_vec())
  }

  #[must_use]
  pub fn relay(addr: &[u8]) -> Self {
    Self::new(EndpointKind::Relay, addr.to_vec())
  }

  #[must_use]
  pub fn ssh(addr: &[u8]) -> Self {
    Self::new(EndpointKind::Ssh, addr.to_vec())
  }
}

impl Encode for PeerEndpoint {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    self.kind.encode(w)?;
    encode_bounded_bytes(w, &self.addr, MAX_ENDPOINT_LEN)
  }
}

impl<'de> Decode<'de> for PeerEndpoint {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let kind = EndpointKind::decode(r)?;
    let addr = decode_bounded_bytes(r, MAX_ENDPOINT_LEN)?;
    Ok(Self { kind, addr })
  }
}
