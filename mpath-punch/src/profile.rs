use mpath_codec::{
  Decode, Encode, Reader, Result as CodecResult, Writer, decode_vec_bounded, encode_slice,
};
use mpath_link::LinkAddr;
use mpath_nat::NatType;

/// Control message kinds within [`mpath_ctl::NS_PUNCH`].
pub const MSG_PUNCH_PROFILE: u16 = 0x0100;
pub const MSG_PUNCH_GLARE_ACK: u16 = 0x0101;
pub const MSG_PUNCH_FALLBACK_RELAY: u16 = 0x0102;

/// Maximum candidate addresses advertised in one punch profile.
pub const MAX_CANDIDATE_CNT: usize = 32;

/// Single reachable local, UPnP, or STUN-reflexive candidate endpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate {
  pub addr: LinkAddr,
  pub priority: u32,
  pub reflexive: bool,
}

impl Encode for Candidate {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    self.addr.encode(w)?;
    w.u32_be(self.priority)?;
    w.bool(self.reflexive)
  }
}

impl<'de> Decode<'de> for Candidate {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self {
      addr: LinkAddr::decode(r)?,
      priority: r.u32_be()?,
      reflexive: r.bool()?,
    })
  }
}

/// NAT classification, predicted stride, tie-break nonce, and candidate endpoints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PunchProfile {
  pub nat: NatType,
  pub stride: i16,
  pub nonce: u64,
  pub candidate_li: Vec<Candidate>,
}

impl PunchProfile {
  #[must_use]
  pub fn new(nat: NatType, stride: i16, nonce: u64, candidate_li: Vec<Candidate>) -> Self {
    Self {
      nat,
      stride,
      nonce,
      candidate_li,
    }
  }
}

impl Encode for PunchProfile {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    self.nat.encode(w)?;
    w.i16_be(self.stride)?;
    w.u64_be(self.nonce)?;
    encode_slice(w, &self.candidate_li, MAX_CANDIDATE_CNT)
  }
}

impl<'de> Decode<'de> for PunchProfile {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let nat = NatType::decode(r)?;
    let stride = r.i16_be()?;
    let nonce = r.u64_be()?;
    let candidate_li = decode_vec_bounded(r, MAX_CANDIDATE_CNT)?;
    Ok(Self {
      nat,
      stride,
      nonce,
      candidate_li,
    })
  }
}
