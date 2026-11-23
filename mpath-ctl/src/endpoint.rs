use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer};

/// Maximum encoded peer endpoint address length.
pub const MAX_ENDPOINT_LEN: usize = 1024;

/// Underlying network used to bootstrap the initial control channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EndpointKind {
  Direct,
  Relay,
  Yggdrasil,
  Mycelium,
  Veilid,
  Custom(u8),
  Ssh,
}

impl Encode for EndpointKind {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    match *self {
      Self::Direct => w.u8(0),
      Self::Relay => w.u8(1),
      Self::Yggdrasil => w.u8(2),
      Self::Mycelium => w.u8(3),
      Self::Veilid => w.u8(4),
      Self::Custom(id) => {
        w.u8(5)?;
        w.u8(id)
      }
      Self::Ssh => w.u8(6),
    }
  }
}

impl<'de> Decode<'de> for EndpointKind {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    match r.u8()? {
      0 => Ok(Self::Direct),
      1 => Ok(Self::Relay),
      2 => Ok(Self::Yggdrasil),
      3 => Ok(Self::Mycelium),
      4 => Ok(Self::Veilid),
      5 => Ok(Self::Custom(r.u8()?)),
      6 => Ok(Self::Ssh),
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
  pub fn yggdrasil(addr: &[u8]) -> Self {
    Self::new(EndpointKind::Yggdrasil, addr.to_vec())
  }

  #[must_use]
  pub fn mycelium(addr: &[u8]) -> Self {
    Self::new(EndpointKind::Mycelium, addr.to_vec())
  }

  #[must_use]
  pub fn veilid(addr: &[u8]) -> Self {
    Self::new(EndpointKind::Veilid, addr.to_vec())
  }

  #[must_use]
  pub fn ssh(addr: &[u8]) -> Self {
    Self::new(EndpointKind::Ssh, addr.to_vec())
  }
}

impl Encode for PeerEndpoint {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    if self.addr.len() > MAX_ENDPOINT_LEN {
      return Err(CodecError::BufferFull);
    }
    self.kind.encode(w)?;
    w.varint(u64::try_from(self.addr.len()).map_err(|_| CodecError::BufferFull)?)?;
    w.buf(&self.addr)
  }
}

impl<'de> Decode<'de> for PeerEndpoint {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let kind = EndpointKind::decode(r)?;
    let raw_len = r.varint()?;
    let len = usize::try_from(raw_len).map_err(|_| CodecError::Truncated)?;
    if len > MAX_ENDPOINT_LEN {
      return Err(CodecError::Truncated);
    }
    let slice = r.take(len)?;
    Ok(Self {
      kind,
      addr: slice.to_vec(),
    })
  }
}
