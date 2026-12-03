use std::{
  fmt::{self, Debug, Formatter},
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6},
  ops::{BitOr, BitOrAssign},
};

use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer};

use crate::{Error, Result};

/// IP ECN codepoint: not ECN-capable transport.
pub const ECN_NOT_ECT: u8 = 0b00;
/// IP ECN codepoint: ECN-capable transport, ECT(1).
pub const ECN_ECT1: u8 = 0b01;
/// IP ECN codepoint: ECN-capable transport, ECT(0).
pub const ECN_ECT0: u8 = 0b10;
/// IP ECN codepoint: congestion experienced.
pub const ECN_CE: u8 = 0b11;

/// Returns `true` when `ip` is a real globally routable public IPv4 address.
///
/// Rejects RFC 1918, Tailscale/CGNAT `100.64.0.0/10`, Clash/Mihomo fake-IP
/// `198.18.0.0/15`, loopback, link-local, documentation, multicast, and reserved ranges.
#[must_use]
pub const fn is_public_ipv4(ip: Ipv4Addr) -> bool {
  let [a, b, c, _] = ip.octets();
  if ip.is_unspecified()
    || ip.is_loopback()
    || ip.is_link_local()
    || ip.is_multicast()
    || ip.is_broadcast()
    || ip.is_documentation()
  {
    return false;
  }
  !(a == 0
    || a == 10
    || (a == 100 && (b & 0xC0) == 0x40)
    || (a == 172 && (b & 0xF0) == 0x10)
    || (a == 192 && b == 0 && (c == 0 || c == 2))
    || (a == 192 && b == 168)
    || (a == 198 && (b & 0xFE) == 0x12)
    || (a == 198 && b == 51 && c == 100)
    || (a == 203 && b == 0 && c == 113)
    || a >= 224)
}

/// Returns `true` when `ip` is a globally routable `2000::/3` public IPv6 unicast
/// address, excluding ULA (`fc00::/7`, including Tailscale `fd7a:115c:a1e0::/48`),
/// link-local (`fe80::/10`), Teredo (`2001::/32`), 6to4 (`2002::/16`), and documentation.
#[must_use]
pub const fn is_public_ipv6(ip: Ipv6Addr) -> bool {
  let seg = ip.segments();
  if (seg[0] & 0xE000) != 0x2000 {
    return false;
  }
  if seg[0] == 0x2001
    && (seg[1] == 0 || seg[1] == 2 || (seg[1] & 0xFFF0) == 0x0010 || seg[1] == 0x0db8)
  {
    return false;
  }
  if seg[0] == 0x2002 {
    return false;
  }
  true
}

/// Returns `true` for globally routable public IPv4 or IPv6 addresses.
#[must_use]
pub const fn is_public_ip(ip: IpAddr) -> bool {
  match ip {
    IpAddr::V4(v4) => is_public_ipv4(v4),
    IpAddr::V6(v6) => is_public_ipv6(v6),
  }
}

/// Encodes optional IPv4/IPv6 endpoint hint for wire transport.
#[inline]
pub fn encode_opt_ip(ip: Option<IpAddr>, w: &mut Writer<'_>) -> CodecResult<()> {
  match ip {
    None => w.u8(0),
    Some(IpAddr::V4(v4)) => {
      w.u8(4)?;
      w.buf(&v4.octets())
    }
    Some(IpAddr::V6(v6)) => {
      w.u8(6)?;
      w.buf(&v6.octets())
    }
  }
}

/// Decodes optional IPv4/IPv6 endpoint hint from wire transport.
#[inline]
pub fn decode_opt_ip(r: &mut Reader<'_>) -> CodecResult<Option<IpAddr>> {
  match r.u8()? {
    0 => Ok(None),
    4 => {
      let oct: [u8; 4] = r.array()?;
      Ok(Some(IpAddr::V4(Ipv4Addr::from(oct))))
    }
    6 => {
      let oct: [u8; 16] = r.array()?;
      Ok(Some(IpAddr::V6(Ipv6Addr::from(oct))))
    }
    _ => Err(CodecError::Enum),
  }
}

/// Transport family a link speaks on the wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum LinkKind {
  /// Single IPv4 UDP socket.
  UdpV4 = 1,
  /// IPv6-only UDP socket.
  UdpV6 = 2,
  /// One IPv6 socket with `IPV6_V6ONLY` off (or a v4+v6 pair as fallback).
  UdpDual = 3,
  Relay = 4,
  Overlay = 5,
  InMemory = 6,
  /// IPv4 TCP stream carrier.
  TcpV4 = 7,
  /// IPv6 TCP stream carrier.
  TcpV6 = 8,
  /// Dual-stack TCP carrier.
  TcpDual = 9,
  /// Third-party transport address.
  Custom = 255,
}

impl LinkKind {
  #[must_use]
  pub const fn from_u8(v: u8) -> Option<Self> {
    match v {
      1 => Some(Self::UdpV4),
      2 => Some(Self::UdpV6),
      3 => Some(Self::UdpDual),
      4 => Some(Self::Relay),
      5 => Some(Self::Overlay),
      6 => Some(Self::InMemory),
      7 => Some(Self::TcpV4),
      8 => Some(Self::TcpV6),
      9 => Some(Self::TcpDual),
      255 => Some(Self::Custom),
      _ => None,
    }
  }

  #[must_use]
  pub const fn to_u8(self) -> u8 {
    self as u8
  }

  /// True for kinds backed by a real UDP socket address.
  #[must_use]
  pub const fn is_udp(self) -> bool {
    matches!(self, Self::UdpV4 | Self::UdpV6 | Self::UdpDual)
  }

  /// True for kinds backed by a TCP stream socket address.
  #[must_use]
  pub const fn is_tcp(self) -> bool {
    matches!(self, Self::TcpV4 | Self::TcpV6 | Self::TcpDual)
  }

  /// True for OS IP-socket carriers (UDP or TCP).
  #[must_use]
  pub const fn is_socket(self) -> bool {
    self.is_udp() || self.is_tcp()
  }
}

/// Capability bits a link advertises; `bitflags` semantics with zero deps.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct LinkCaps(u16);

impl LinkCaps {
  pub const NONE: Self = Self(0);
  pub const BATCH_SEND: Self = Self(1 << 0);
  pub const BATCH_RECV: Self = Self(1 << 1);
  pub const GSO: Self = Self(1 << 2);
  pub const ECN: Self = Self(1 << 3);
  pub const IPV6: Self = Self(1 << 4);
  pub const LOCAL_ONLY: Self = Self(1 << 5);
  /// Reliable ordered stream carrier (TCP/TLS); disables packet-level ARQ/CC on that path.
  pub const RELIABLE_STREAM: Self = Self(1 << 6);
  /// Identity-free multiplexed relay framing (`ChannelData`).
  pub const MULTIPLEX_RELAY: Self = Self(1 << 7);
  /// Kernel UDP Generic Receive Offload (`UDP_GRO`) enabled on socket.
  pub const GRO: Self = Self(1 << 8);
  /// Socket could not enforce Don't Fragment; MTU upward probing should be skipped.
  pub const MAY_FRAGMENT: Self = Self(1 << 9);

  /// Mask of all named flags; `Debug` renders the rest as hex.
  const KNOWN_MASK: u16 = (1 << 10) - 1;

  #[must_use]
  pub const fn bits(self) -> u16 {
    self.0
  }

  #[must_use]
  pub const fn from_bits_retain(bits: u16) -> Self {
    Self(bits)
  }

  #[must_use]
  pub const fn contains(self, other: Self) -> bool {
    self.0 & other.0 == other.0
  }

  pub const fn insert(&mut self, other: Self) {
    self.0 |= other.0;
  }

  #[must_use]
  pub const fn is_empty(self) -> bool {
    self.0 == 0
  }
}

const CAP_NAME_LI: [(LinkCaps, &str); 10] = [
  (LinkCaps::BATCH_SEND, "BATCH_SEND"),
  (LinkCaps::BATCH_RECV, "BATCH_RECV"),
  (LinkCaps::GSO, "GSO"),
  (LinkCaps::ECN, "ECN"),
  (LinkCaps::IPV6, "IPV6"),
  (LinkCaps::LOCAL_ONLY, "LOCAL_ONLY"),
  (LinkCaps::RELIABLE_STREAM, "RELIABLE_STREAM"),
  (LinkCaps::MULTIPLEX_RELAY, "MULTIPLEX_RELAY"),
  (LinkCaps::GRO, "GRO"),
  (LinkCaps::MAY_FRAGMENT, "MAY_FRAGMENT"),
];

impl Debug for LinkCaps {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    if self.0 == 0 {
      return f.write_str("LinkCaps(0)");
    }
    f.write_str("LinkCaps(")?;
    let mut first = true;
    for (cap, name) in CAP_NAME_LI {
      if !self.contains(cap) {
        continue;
      }
      if !first {
        f.write_str("|")?;
      }
      f.write_str(name)?;
      first = false;
    }
    let unknown = self.0 & !LinkCaps::KNOWN_MASK;
    if unknown != 0 {
      if !first {
        f.write_str("|")?;
      }
      write!(f, "{unknown:#06x}")?;
    }
    f.write_str(")")
  }
}

impl BitOr for LinkCaps {
  type Output = Self;

  fn bitor(self, rhs: Self) -> Self {
    Self(self.0 | rhs.0)
  }
}

impl BitOrAssign for LinkCaps {
  fn bitor_assign(&mut self, rhs: Self) {
    self.0 |= rhs.0;
  }
}

/// Numeric handle of one link inside a node; opaque outside its owner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LinkId(pub u32);

impl Encode for LinkId {
  #[inline]
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u32_be(self.0)
  }
}

impl<'de> Decode<'de> for LinkId {
  #[inline]
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Ok(Self(r.u32_be()?))
  }
}

impl From<u32> for LinkId {
  fn from(v: u32) -> Self {
    Self(v)
  }
}

impl From<LinkId> for u32 {
  fn from(id: LinkId) -> Self {
    id.0
  }
}

/// Fixed wire size of [`LinkAddr`].
pub const ADDR_WIRE_LEN: usize = 1 + 2 + 16 + 4;

/// IPv4 is always stored v4-mapped (`::ffff:a.b.c.d`) so one field serves
/// both families.
const IPV4_MAP: [u8; 12] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff];

#[inline]
const fn v4_mapped(oct: [u8; 4]) -> [u8; 16] {
  [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, oct[0], oct[1], oct[2], oct[3],
  ]
}

#[inline]
const fn from_socket_with_kind(sa: SocketAddr, v4_kind: LinkKind, v6_kind: LinkKind) -> LinkAddr {
  match sa {
    SocketAddr::V4(v4) => LinkAddr {
      kind: v4_kind,
      port_hint: v4.port(),
      ip: v4_mapped(v4.ip().octets()),
      scope_id: 0,
    },
    SocketAddr::V6(v6) => LinkAddr {
      kind: v6_kind,
      port_hint: v6.port(),
      ip: v6.ip().octets(),
      scope_id: v6.scope_id(),
    },
  }
}

/// Opaque datagram endpoint.
///
/// For `UdpV4`/`UdpV6` it round-trips through [`SocketAddr`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LinkAddr {
  pub kind: LinkKind,
  pub port_hint: u16,
  /// Native IPv6 or IPv4-mapped IPv6 (`::ffff:a.b.c.d`).
  pub ip: [u8; 16],
  pub scope_id: u32,
}

impl LinkAddr {
  /// Zero address of `kind`; usable as an unset placeholder.
  #[must_use]
  pub const fn unspec(kind: LinkKind) -> Self {
    Self {
      kind,
      port_hint: 0,
      ip: [0; 16],
      scope_id: 0,
    }
  }

  /// Builds an IPv4 loopback UDP link address (`127.0.0.1:port`).
  #[must_use]
  #[inline]
  pub const fn loopback_v4(port: u16) -> Self {
    Self {
      kind: LinkKind::UdpV4,
      port_hint: port,
      ip: v4_mapped([127, 0, 0, 1]),
      scope_id: 0,
    }
  }

  #[must_use]
  #[inline]
  pub const fn from_socket_addr(sa: SocketAddr) -> Self {
    from_socket_with_kind(sa, LinkKind::UdpV4, LinkKind::UdpV6)
  }

  #[must_use]
  #[inline]
  pub const fn from_tcp_addr(sa: SocketAddr) -> Self {
    from_socket_with_kind(sa, LinkKind::TcpV4, LinkKind::TcpV6)
  }

  /// Socket form of the address. IPv4 is read back from the mapped tail
  /// (`ip[12..16]`), so hand-built addresses must use the v4-mapped form.
  #[inline]
  pub fn to_socket_addr(&self) -> Result<SocketAddr> {
    match self.kind {
      LinkKind::UdpV4 | LinkKind::TcpV4 => Ok(SocketAddr::V4(SocketAddrV4::new(
        Ipv4Addr::new(self.ip[12], self.ip[13], self.ip[14], self.ip[15]),
        self.port_hint,
      ))),
      LinkKind::UdpV6 | LinkKind::TcpV6 => Ok(SocketAddr::V6(SocketAddrV6::new(
        Ipv6Addr::from(self.ip),
        self.port_hint,
        0,
        self.scope_id,
      ))),
      _ => Err(Error::Addr),
    }
  }

  /// True when `ip` carries the IPv4-mapped prefix.
  #[must_use]
  #[inline]
  pub fn is_v4_mapped(&self) -> bool {
    self.ip[0..12] == IPV4_MAP
  }
}

impl Encode for LinkAddr {
  #[inline]
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u8(self.kind.to_u8())?;
    w.u16_be(self.port_hint)?;
    w.buf(&self.ip)?;
    w.u32_be(self.scope_id)
  }
}

impl<'de> Decode<'de> for LinkAddr {
  #[inline]
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let kind = LinkKind::from_u8(r.u8()?).ok_or(CodecError::Enum)?;
    Ok(Self {
      kind,
      port_hint: r.u16_be()?,
      ip: r.array()?,
      scope_id: r.u32_be()?,
    })
  }
}

/// Static description of one link, filled once at bind time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkMeta {
  pub id: LinkId,
  pub kind: LinkKind,
  pub caps: LinkCaps,
  /// Upper bound for a single datagram payload.
  pub mtu: u16,
  /// Max segments per GSO send; 1 when GSO is unavailable.
  pub gso_max_seg: u16,
  pub local: LinkAddr,
}

/// Receive completion metadata including offload segment size, ECN bits, and
/// the in-place plaintext offset.
///
/// `len` is the number of valid bytes from offset `0` of the delivered buffer.
/// `head` is the offset of the first plaintext byte inside the buffer: a
/// decryption layer that leaves its wire header in place reports `head > 0`
/// instead of shifting the payload with a `memmove`.
///
/// For a `gso_seg > 0` run with `head > 0`, every segment starts with the same
/// `head`-byte header and the segments follow each other at `gso_seg` wire
/// stride. With `head == 0` the run was compacted to plaintext stride instead.
///
/// `buf_idx` is the index of the caller buffer that actually holds the packet;
/// a batch receive that drops a corrupt datagram can leave survivors in their
/// original slots instead of copying them down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RxMeta {
  pub len: usize,
  pub src: LinkAddr,
  pub gso_seg: u16,
  pub ecn: u8,
  pub head: u16,
  pub buf_idx: u16,
}

impl RxMeta {
  /// Zeroed metadata for a buffer that has not received anything yet.
  pub const DEFAULT: Self = Self {
    len: 0,
    src: LinkAddr::unspec(LinkKind::UdpV4),
    gso_seg: 0,
    ecn: 0,
    head: 0,
    buf_idx: 0,
  };

  /// Metadata for `len` bytes at offset zero of buffer `0`.
  #[must_use]
  pub const fn plain(len: usize, src: LinkAddr, gso_seg: u16, ecn: u8) -> Self {
    Self {
      len,
      src,
      gso_seg,
      ecn,
      head: 0,
      buf_idx: 0,
    }
  }
}

impl Default for RxMeta {
  fn default() -> Self {
    Self::DEFAULT
  }
}

// The five trailing bytes of padding on 64-bit targets must absorb the new
// fields so a completion record stays inside a single cache line.
const _: () = assert!(size_of::<RxMeta>() <= 40);
