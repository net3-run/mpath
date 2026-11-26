use std::{
  fmt::{self, Debug, Formatter},
  net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6},
  ops::{BitOr, BitOrAssign},
};

use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer};

use crate::{Error, Result};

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
  /// Third-party transport identified by `raw`.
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

  /// Mask of all named flags; `Debug` renders the rest as hex.
  const KNOWN_MASK: u16 = (1 << 8) - 1;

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

const CAP_NAMES: [(LinkCaps, &str); 8] = [
  (LinkCaps::BATCH_SEND, "BATCH_SEND"),
  (LinkCaps::BATCH_RECV, "BATCH_RECV"),
  (LinkCaps::GSO, "GSO"),
  (LinkCaps::ECN, "ECN"),
  (LinkCaps::IPV6, "IPV6"),
  (LinkCaps::LOCAL_ONLY, "LOCAL_ONLY"),
  (LinkCaps::RELIABLE_STREAM, "RELIABLE_STREAM"),
  (LinkCaps::MULTIPLEX_RELAY, "MULTIPLEX_RELAY"),
];

impl Debug for LinkCaps {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    if self.0 == 0 {
      return f.write_str("LinkCaps(0)");
    }
    f.write_str("LinkCaps(")?;
    let mut first = true;
    for (cap, name) in CAP_NAMES {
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
      write!(f, "|{unknown:#06x}")?;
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
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u32_be(self.0)
  }
}

impl<'de> Decode<'de> for LinkId {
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
pub const ADDR_WIRE_LEN: usize = 1 + 2 + 16 + 4 + 1 + 64;

/// IPv4 is always stored v4-mapped (`::ffff:a.b.c.d`) so one field serves
/// both families.
const IPV4_MAP: [u8; 12] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff];

/// Full 16-byte seed for a v4-mapped `ip`.
const IPV4_MAP16: [u8; 16] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0, 0, 0, 0];

/// Opaque datagram endpoint.
///
/// For `UdpV4`/`UdpV6` it round-trips through [`SocketAddr`]; for
/// `LinkKind::Custom` it is an opaque tag carried in `raw`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LinkAddr {
  pub kind: LinkKind,
  pub port_hint: u16,
  /// Native IPv6 or IPv4-mapped IPv6 (`::ffff:a.b.c.d`).
  pub ip: [u8; 16],
  pub scope_id: u32,
  /// Meaningful prefix of `raw`, always <= 64.
  pub raw_len: u8,
  pub raw: [u8; 64],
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
      raw_len: 0,
      raw: [0; 64],
    }
  }

  #[must_use]
  pub fn from_socket_addr(sa: SocketAddr) -> Self {
    let mut addr = Self::unspec(match sa {
      SocketAddr::V4(_) => LinkKind::UdpV4,
      SocketAddr::V6(_) => LinkKind::UdpV6,
    });
    match sa {
      SocketAddr::V4(v4) => {
        addr.ip = IPV4_MAP16;
        addr.port_hint = v4.port();
        addr.ip[12..16].copy_from_slice(&v4.ip().octets());
      }
      SocketAddr::V6(v6) => {
        addr.port_hint = v6.port();
        addr.ip = v6.ip().octets();
        addr.scope_id = v6.scope_id();
      }
    }
    addr
  }

  #[must_use]
  pub fn from_tcp_addr(sa: SocketAddr) -> Self {
    let mut addr = Self::from_socket_addr(sa);
    addr.kind = match sa {
      SocketAddr::V4(_) => LinkKind::TcpV4,
      SocketAddr::V6(_) => LinkKind::TcpV6,
    };
    addr
  }

  /// Socket form of the address. IPv4 is read back from the mapped tail
  /// (`ip[12..16]`), so hand-built addresses must use the v4-mapped form.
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
  pub fn is_v4_mapped(&self) -> bool {
    self.ip[0..12] == IPV4_MAP
  }
}

impl Encode for LinkAddr {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u8(self.kind.to_u8())?;
    w.u16_be(self.port_hint)?;
    w.buf(&self.ip)?;
    w.u32_be(self.scope_id)?;
    w.u8(self.raw_len)?;
    w.buf(&self.raw)
  }
}

impl<'de> Decode<'de> for LinkAddr {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    let kind = LinkKind::from_u8(r.u8()?).ok_or(CodecError::Enum)?;
    Ok(Self {
      kind,
      port_hint: r.u16_be()?,
      ip: r.array()?,
      scope_id: r.u32_be()?,
      raw_len: r.u8()?,
      raw: r.array()?,
    })
  }
}

/// Per-datagram receive metadata.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinkRecvMeta {
  /// Payload bytes written into the receive buffer.
  pub len: usize,
  /// Coalesced segment size when GRO is active; equals `len` otherwise.
  pub stride: usize,
  /// Raw low TOS/traffic-class byte of the datagram; 0 when unset.
  pub ecn: u8,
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

/// One receive slot of a batch: the caller owns `buf`, the callee fills
/// `src` and `meta` for every slot up to the returned count.
pub struct RxSlot<'a> {
  pub buf: &'a mut [u8],
  pub src: LinkAddr,
  pub meta: LinkRecvMeta,
}

impl<'a> RxSlot<'a> {
  #[must_use]
  pub fn new(buf: &'a mut [u8]) -> Self {
    Self {
      buf,
      src: LinkAddr::unspec(LinkKind::Custom),
      meta: LinkRecvMeta::default(),
    }
  }
}

impl Debug for RxSlot<'_> {
  fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
    f.debug_struct("RxSlot")
      .field("buf_len", &self.buf.len())
      .field("src", &self.src)
      .field("meta", &self.meta)
      .finish()
  }
}
