//! Sans-I/O NAT-PMP (RFC 6886) and PCP (RFC 6887) port-mapping codecs.
//!
//! Callers own the UDP socket and clock; this module only builds requests and
//! parses responses, so the same logic is testable without a gateway.

use std::net::{Ipv4Addr, Ipv6Addr};

use mpath_codec::{Reader, Writer};

use crate::{
  error::{Error, Result},
  nat_type::NatType,
};

/// NAT-PMP wire version.
pub const NATPMP_VERSION: u8 = 0;
/// PCP wire version.
pub const PCP_VERSION: u8 = 2;
/// PCP `MAP` opcode.
pub const PCP_OP_MAP: u8 = 1;
/// PCP success result code.
pub const PCP_SUCCESS: u8 = 0;
/// Recommended PCP mapping lifetime (2 hours).
pub const PCP_LIFETIME_SEC: u32 = 7_200;
/// Recommended NAT-PMP renewal interval (half the one-hour default lifetime).
pub const NATPMP_RENEW_SEC: u32 = 1_800;

const NATPMP_OP_PUBLIC: u8 = 0;
const NATPMP_OP_MAP_UDP: u8 = 1;
const NATPMP_OP_MAP_TCP: u8 = 2;
const NATPMP_RESP_FLAG: u8 = 0x80;
const PCP_RESP_FLAG: u8 = 0x80;
const PCP_HEAD_LEN: usize = 24;
const PCP_MAP_BODY_LEN: usize = 36;
const PCP_MAP_REQ_LEN: usize = PCP_HEAD_LEN + PCP_MAP_BODY_LEN;
const PCP_MAP_RESP_LEN: usize = PCP_HEAD_LEN + PCP_MAP_BODY_LEN;

/// Transport protocol of a port mapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapProtocol {
  Udp,
  Tcp,
}

impl MapProtocol {
  /// PCP IP protocol number (`6` TCP, `17` UDP).
  #[must_use]
  pub const fn pcp_proto(self) -> u8 {
    match self {
      Self::Udp => 17,
      Self::Tcp => 6,
    }
  }

  const fn natpmp_op(self) -> u8 {
    match self {
      Self::Udp => NATPMP_OP_MAP_UDP,
      Self::Tcp => NATPMP_OP_MAP_TCP,
    }
  }

  fn from_pcp(proto: u8) -> Option<Self> {
    match proto {
      17 => Some(Self::Udp),
      6 => Some(Self::Tcp),
      _ => None,
    }
  }

  fn from_natpmp(op: u8) -> Option<Self> {
    match op {
      NATPMP_OP_MAP_UDP => Some(Self::Udp),
      NATPMP_OP_MAP_TCP => Some(Self::Tcp),
      _ => None,
    }
  }
}

/// Requested mapping shared by both protocols. A zero lifetime deletes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapRequest {
  pub protocol: MapProtocol,
  pub internal_port: u16,
  pub suggested_external_port: u16,
  pub lifetime_sec: u32,
}

impl MapRequest {
  /// Encodes a 12-byte NAT-PMP mapping request.
  ///
  /// # Errors
  /// Returns [`Error::Codec`] when `buf` is shorter than 12 bytes.
  pub fn encode_natpmp(&self, buf: &mut [u8]) -> Result<usize> {
    let mut w = Writer::new(buf);
    w.u8(NATPMP_VERSION)?;
    w.u8(self.protocol.natpmp_op())?;
    w.u16_be(0)?;
    w.u16_be(self.internal_port)?;
    w.u16_be(self.suggested_external_port)?;
    w.u32_be(self.lifetime_sec)?;
    Ok(w.position())
  }

  /// Encodes a 60-byte PCP `MAP` request for `client_ip`.
  ///
  /// # Errors
  /// Returns [`Error::Codec`] when `buf` is shorter than 60 bytes.
  pub fn encode_pcp(&self, buf: &mut [u8], client_ip: Ipv6Addr, nonce: &[u8; 12]) -> Result<usize> {
    let mut w = Writer::new(buf);
    w.u8(PCP_VERSION)?;
    w.u8(PCP_OP_MAP)?;
    w.u16_be(0)?;
    w.u32_be(self.lifetime_sec)?;
    w.buf(&client_ip.octets())?;
    w.buf(nonce)?;
    w.u8(self.protocol.pcp_proto())?;
    w.buf(&[0u8; 3])?;
    w.u16_be(self.internal_port)?;
    w.u16_be(self.suggested_external_port)?;
    w.buf(&[0u8; 16])?;
    debug_assert_eq!(w.position(), PCP_MAP_REQ_LEN);
    Ok(w.position())
  }

  /// Encodes a 2-byte NAT-PMP public-address request.
  ///
  /// # Errors
  /// Returns [`Error::Codec`] when `buf` is shorter than 2 bytes.
  pub fn encode_natpmp_public(buf: &mut [u8]) -> Result<usize> {
    let mut w = Writer::new(buf);
    w.u8(NATPMP_VERSION)?;
    w.u8(NATPMP_OP_PUBLIC)?;
    Ok(w.position())
  }
}

/// Successful mapping granted by the gateway.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapLease {
  pub protocol: MapProtocol,
  /// Public endpoint the gateway allocated.
  pub external_ip: Ipv6Addr,
  pub external_port: u16,
  pub internal_port: u16,
  pub lifetime_sec: u32,
  /// Gateway uptime seconds at the time of the reply (NAT-PMP epoch / PCP epoch).
  pub epoch_sec: u32,
}

/// PCP `MAP` response, including the result code so callers can log denials.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PcpMapResponse {
  pub result: u8,
  pub lease: Option<MapLease>,
}

/// Parses a NAT-PMP mapping response (`opcode 129`/`130`).
///
/// # Errors
/// Rejects truncated frames, a non-response opcode, an unsupported version,
/// non-zero result codes ([`Error::NatPmpStatus`]), and unknown protocols.
pub fn decode_natpmp_map(buf: &[u8]) -> Result<MapLease> {
  if buf.len() < 16 {
    return Err(Error::Codec(mpath_codec::Error::Truncated));
  }
  let mut r = Reader::new(buf);
  let version = r.u8()?;
  if version != NATPMP_VERSION {
    return Err(Error::Codec(mpath_codec::Error::Enum));
  }
  let opcode = r.u8()?;
  let protocol = MapProtocol::from_natpmp(opcode & !NATPMP_RESP_FLAG)
    .ok_or(Error::Codec(mpath_codec::Error::Enum))?;
  if opcode & NATPMP_RESP_FLAG == 0 {
    return Err(Error::Codec(mpath_codec::Error::Enum));
  }
  let status = r.u16_be()?;
  if status != 0 {
    return Err(Error::NatPmpStatus(status));
  }
  let epoch_sec = r.u32_be()?;
  let internal_port = r.u16_be()?;
  let external_port = r.u16_be()?;
  let lifetime_sec = r.u32_be()?;
  Ok(MapLease {
    protocol,
    external_ip: Ipv6Addr::UNSPECIFIED,
    external_port,
    internal_port,
    lifetime_sec,
    epoch_sec,
  })
}

/// Parses a NAT-PMP public-address response (`opcode 128`).
///
/// # Errors
/// Rejects truncated frames, a wrong opcode, and non-zero result codes.
pub fn decode_natpmp_public(buf: &[u8]) -> Result<(Ipv4Addr, u32)> {
  if buf.len() < 12 {
    return Err(Error::Codec(mpath_codec::Error::Truncated));
  }
  let mut r = Reader::new(buf);
  if r.u8()? != NATPMP_VERSION {
    return Err(Error::Codec(mpath_codec::Error::Enum));
  }
  if r.u8()? != (NATPMP_OP_PUBLIC | NATPMP_RESP_FLAG) {
    return Err(Error::Codec(mpath_codec::Error::Enum));
  }
  let status = r.u16_be()?;
  if status != 0 {
    return Err(Error::NatPmpStatus(status));
  }
  let epoch_sec = r.u32_be()?;
  let [a, b, c, d] = r.array::<4>()?;
  Ok((Ipv4Addr::new(a, b, c, d), epoch_sec))
}

/// Parses a PCP `MAP` response. Error responses carry a result code and no lease.
///
/// # Errors
/// Rejects truncated frames (shorter than the 24-byte PCP header), wrong
/// version/opcode, and unknown protocols on success responses.
pub fn decode_pcp_map(buf: &[u8]) -> Result<PcpMapResponse> {
  if buf.len() < PCP_HEAD_LEN {
    return Err(Error::Codec(mpath_codec::Error::Truncated));
  }
  let mut r = Reader::new(buf);
  if r.u8()? != PCP_VERSION {
    return Err(Error::Codec(mpath_codec::Error::Enum));
  }
  let opcode = r.u8()?;
  if opcode != (PCP_OP_MAP | PCP_RESP_FLAG) {
    return Err(Error::Codec(mpath_codec::Error::Enum));
  }
  r.u8()?;
  let result = r.u8()?;
  let lifetime_sec = r.u32_be()?;
  let epoch_sec = r.u32_be()?;
  r.skip(12)?;
  if result != PCP_SUCCESS {
    return Ok(PcpMapResponse {
      result,
      lease: None,
    });
  }
  if buf.len() < PCP_MAP_RESP_LEN {
    return Err(Error::Codec(mpath_codec::Error::Truncated));
  }
  let nonce = r.array::<12>()?;
  let _ = nonce;
  let protocol = MapProtocol::from_pcp(r.u8()?).ok_or(Error::Codec(mpath_codec::Error::Enum))?;
  r.skip(3)?;
  let internal_port = r.u16_be()?;
  let external_port = r.u16_be()?;
  let external_ip = Ipv6Addr::from(r.array::<16>()?);
  Ok(PcpMapResponse {
    result,
    lease: Some(MapLease {
      protocol,
      external_ip,
      external_port,
      internal_port,
      lifetime_sec,
      epoch_sec,
    }),
  })
}

/// Returns the recommended renewal interval for a granted lease: half its
/// lifetime, clamped to at least one minute and at most the NAT-PMP default.
#[must_use]
pub const fn renew_after_sec(lifetime_sec: u32) -> u32 {
  let half = lifetime_sec / 2;
  if half < 60 {
    60
  } else if half > NATPMP_RENEW_SEC {
    NATPMP_RENEW_SEC
  } else {
    half
  }
}

/// True when the gateway answer should be retried with a different protocol.
///
/// PCP result codes 2 (`NOT_AUTHORIZED`) and 8 (`NO_RESOURCES`) are terminal
/// for this request tuple; other failures are worth retrying after the epoch.
#[must_use]
pub const fn pcp_retryable(result: u8) -> bool {
  !matches!(result, 2 | 8)
}

/// Picks the mapping protocol that can actually help for `nat`.
///
/// Symmetric and no-PAT paths cannot be fixed by a port mapping on the local
/// gateway, so callers skip the probe entirely.
#[must_use]
pub const fn mapping_useful(nat: NatType) -> bool {
  !matches!(
    nat,
    NatType::OpenInternet
      | NatType::NoPat
      | NatType::Symmetric
      | NatType::SymmetricEasyInc
      | NatType::SymmetricEasyDec
      | NatType::Unknown
  )
}
