use core::str::from_utf8;
use std::{
  net::Ipv4Addr,
  time::{Duration, Instant},
};

use mpath_codec::{Reader, Writer};

use crate::error::{Error, Result};

const NATPMP_VER: u8 = 0;
const OP_EXT_ADDR: u8 = 0;
const OP_MAP_UDP: u8 = 1;
const OP_MAP_TCP: u8 = 2;

/// Protocol providing UPnP/NAT-PMP gateway lease mapping.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum PortMapProto {
  NatPmp = 0,
  UpnpIgd = 1,
}

/// RFC 6886 NAT-PMP external-address request (`[0, 0]`).
#[must_use]
pub const fn encode_natpmp_ext_addr_req() -> [u8; 2] {
  [NATPMP_VER, OP_EXT_ADDR]
}

/// Decoded RFC 6886 NAT-PMP external IPv4 address response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NatPmpExtAddrResp {
  pub result: u16,
  pub epoch: u32,
  pub ext_ip: Ipv4Addr,
}

impl NatPmpExtAddrResp {
  pub fn decode_from(buf: &[u8]) -> Result<Self> {
    let mut r = Reader::new(buf);
    let _ver = r.u8()?;
    let _op = r.u8()?;
    let result = r.u16_be()?;
    if result != 0 {
      return Err(Error::NatPmpStatus(result));
    }
    let epoch = r.u32_be()?;
    let octets = r.array::<4>()?;
    Ok(Self {
      result,
      epoch,
      ext_ip: Ipv4Addr::from(octets),
    })
  }
}

/// RFC 6886 NAT-PMP UDP/TCP port mapping request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NatPmpMapReq {
  pub is_tcp: bool,
  pub internal_port: u16,
  pub external_port: u16,
  pub lifetime_sec: u32,
}

impl NatPmpMapReq {
  pub fn encode_to(&self, buf: &mut [u8]) -> Result<usize> {
    let mut w = Writer::new(buf);
    w.u8(NATPMP_VER)?;
    w.u8(if self.is_tcp { OP_MAP_TCP } else { OP_MAP_UDP })?;
    w.u16_be(0)?;
    w.u16_be(self.internal_port)?;
    w.u16_be(self.external_port)?;
    w.u32_be(self.lifetime_sec)?;
    Ok(w.position())
  }
}

/// Decoded RFC 6886 NAT-PMP mapping response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NatPmpMapResp {
  pub is_tcp: bool,
  pub result: u16,
  pub epoch: u32,
  pub internal_port: u16,
  pub external_port: u16,
  pub lifetime_sec: u32,
}

impl NatPmpMapResp {
  pub fn decode_from(buf: &[u8]) -> Result<Self> {
    let mut r = Reader::new(buf);
    let _ver = r.u8()?;
    let op = r.u8()?;
    let is_tcp = (op & 0x7F) == OP_MAP_TCP;
    let result = r.u16_be()?;
    if result != 0 {
      return Err(Error::NatPmpStatus(result));
    }
    let epoch = r.u32_be()?;
    let internal_port = r.u16_be()?;
    let external_port = r.u16_be()?;
    let lifetime_sec = r.u32_be()?;
    Ok(Self {
      is_tcp,
      result,
      epoch,
      internal_port,
      external_port,
      lifetime_sec,
    })
  }
}

/// Renders a minimal UPnP IGD `AddPortMapping` SOAP XML body without heap/regex overhead.
#[must_use]
pub fn encode_upnp_add_port_mapping(
  proto: &str,
  external_port: u16,
  internal_ip: &str,
  internal_port: u16,
  lifetime_sec: u32,
) -> String {
  format!(
    "<?xml version=\"1.0\"?>\
     <s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
     s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\">\
     <s:Body><u:AddPortMapping xmlns:u=\"urn:schemas-upnp-org:service:WANIPConnection:1\">\
     <NewRemoteHost></NewRemoteHost>\
     <NewExternalPort>{external_port}</NewExternalPort>\
     <NewProtocol>{proto}</NewProtocol>\
     <NewInternalPort>{internal_port}</NewInternalPort>\
     <NewInternalClient>{internal_ip}</NewInternalClient>\
     <NewEnabled>1</NewEnabled>\
     <NewPortMappingDescription>mpath</NewPortMappingDescription>\
     <NewLeaseDuration>{lifetime_sec}</NewLeaseDuration>\
     </u:AddPortMapping></s:Body></s:Envelope>"
  )
}

/// Extracts `<NewExternalIPAddress>...</NewExternalIPAddress>` from UPnP SOAP XML via slice search.
pub fn parse_upnp_ext_ip(xml: &[u8]) -> Result<Ipv4Addr> {
  const OPEN_TAG: &[u8] = b"<NewExternalIPAddress>";
  const CLOSE_TAG: &[u8] = b"</NewExternalIPAddress>";
  let start = find_subslice(xml, OPEN_TAG).ok_or(Error::UpnpParse)? + OPEN_TAG.len();
  let rel_end = find_subslice(&xml[start..], CLOSE_TAG).ok_or(Error::UpnpParse)?;
  let text = from_utf8(&xml[start..start + rel_end])
    .map_err(|_| Error::UpnpParse)?
    .trim();
  text.parse::<Ipv4Addr>().map_err(|_| Error::UpnpParse)
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
  if needle.is_empty() || haystack.len() < needle.len() {
    return None;
  }
  haystack
    .windows(needle.len())
    .position(|window| window == needle)
}

/// Sans-I/O lease renewal state machine shared by NAT-PMP and UPnP IGD.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortMapLease {
  pub proto: PortMapProto,
  pub internal_port: u16,
  pub external_port: u16,
  pub lifetime: Duration,
  pub next_renew: Instant,
  pub active: bool,
}

impl PortMapLease {
  #[must_use]
  pub fn new(proto: PortMapProto, internal_port: u16, now: Instant) -> Self {
    Self {
      proto,
      internal_port,
      external_port: 0,
      lifetime: Duration::ZERO,
      next_renew: now,
      active: false,
    }
  }

  /// Updates the lease state from a confirmed gateway mapping response,
  /// scheduling renewal at half the granted lifetime.
  pub fn on_mapped(&mut self, external_port: u16, lifetime_sec: u32, now: Instant) {
    self.external_port = external_port;
    let lifetime = Duration::from_secs(u64::from(lifetime_sec));
    self.lifetime = lifetime;
    self.next_renew = now + (lifetime / 2);
    self.active = lifetime_sec > 0 && external_port > 0;
  }

  /// True when the lease has not yet been established or passed its renewal point.
  #[must_use]
  pub fn needs_renew(&self, now: Instant) -> bool {
    !self.active || now >= self.next_renew
  }

  pub fn mark_expired(&mut self) {
    self.active = false;
  }
}
