use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

use aok::{OK, Void};
use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Writer};
use mpath_link::{ADDR_WIRE_LEN, Error, LinkAddr, LinkCaps, LinkId, LinkKind};

fn roundtrip(addr: &LinkAddr) -> LinkAddr {
  let mut wire = [0u8; ADDR_WIRE_LEN];
  let mut w = Writer::new(&mut wire);
  addr.encode(&mut w).unwrap();
  assert_eq!(w.position(), ADDR_WIRE_LEN);
  let mut r = Reader::new(&wire);
  let back = LinkAddr::decode(&mut r).unwrap();
  assert!(r.is_empty());
  back
}

#[test]
fn addr_v4_v6_roundtrip() -> Void {
  let v4 = LinkAddr::from_socket_addr(SocketAddr::V4(SocketAddrV4::new(
    Ipv4Addr::new(192, 168, 7, 9),
    40001,
  )));
  assert_eq!(v4.kind, LinkKind::UdpV4);
  assert!(v4.is_v4_mapped());
  assert_eq!(v4.to_socket_addr()?, "192.168.7.9:40001".parse()?);

  let v6 = LinkAddr::from_socket_addr(SocketAddr::V6(SocketAddrV6::new(
    Ipv6Addr::new(0xfe80, 0, 0, 0, 1, 2, 3, 4),
    40002,
    0x123,
    7,
  )));
  assert_eq!(v6.kind, LinkKind::UdpV6);
  assert!(!v6.is_v4_mapped());

  for addr in [v4, v6] {
    let back = roundtrip(&addr);
    assert_eq!(back, addr);
    assert_eq!(back.to_socket_addr()?, addr.to_socket_addr()?);
  }
  OK
}

#[test]
fn addr_non_socket_kinds_fail_conversion() -> Void {
  for kind in [
    LinkKind::Custom,
    LinkKind::Relay,
    LinkKind::InMemory,
    LinkKind::UdpDual,
  ] {
    let addr = LinkAddr {
      kind,
      ..LinkAddr::unspec(kind)
    };
    assert!(matches!(addr.to_socket_addr(), Err(Error::Addr)));
  }
  OK
}

#[test]
fn addr_decode_rejects_bad_wire() -> Void {
  let addr =
    LinkAddr::from_socket_addr(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 1234)));
  let mut wire = [0u8; ADDR_WIRE_LEN];
  addr.encode(&mut Writer::new(&mut wire)).unwrap();

  let mut bad_kind = wire;
  bad_kind[0] = 0x2a;
  assert_eq!(
    LinkAddr::decode(&mut Reader::new(&bad_kind)),
    Err(CodecError::Enum)
  );

  let truncated = &wire[..ADDR_WIRE_LEN - 1];
  assert_eq!(
    LinkAddr::decode(&mut Reader::new(truncated)),
    Err(CodecError::Truncated)
  );
  OK
}

#[test]
fn link_id_wire_roundtrip() -> Void {
  let id = LinkId(0xdead_beef);
  let mut wire = [0u8; 4];
  id.encode(&mut Writer::new(&mut wire)).unwrap();
  assert_eq!(wire, [0xde, 0xad, 0xbe, 0xef]);
  assert_eq!(LinkId::decode(&mut Reader::new(&wire)), Ok(id));
  OK
}

#[test]
fn caps_bitflags_semantics() -> Void {
  let mut caps = LinkCaps::BATCH_SEND | LinkCaps::GSO;
  assert_eq!(caps.bits(), 0b101);
  assert!(caps.contains(LinkCaps::BATCH_SEND));
  assert!(!caps.contains(LinkCaps::BATCH_RECV));

  caps.insert(LinkCaps::ECN);
  assert!(caps.contains(LinkCaps::GSO | LinkCaps::ECN));
  assert_eq!(caps.bits(), 0b1101);
  assert_eq!(LinkCaps::from_bits_retain(caps.bits()), caps);
  assert!(LinkCaps::default().is_empty());
  assert_eq!(format!("{caps:?}"), "LinkCaps(BATCH_SEND|GSO|ECN)");
  assert_eq!(
    format!("{:?}", LinkCaps::from_bits_retain(0xffff)),
    "LinkCaps(BATCH_SEND|BATCH_RECV|GSO|ECN|IPV6|LOCAL_ONLY|RELIABLE_STREAM|MULTIPLEX_RELAY|GRO|MAY_FRAGMENT|0xfc00)"
  );
  let tcp = LinkAddr::from_tcp_addr("127.0.0.1:4040".parse()?);
  assert_eq!(tcp.kind, LinkKind::TcpV4);
  assert!(tcp.kind.is_tcp());
  assert!(tcp.kind.is_socket());
  assert_eq!(tcp.to_socket_addr()?, "127.0.0.1:4040".parse()?);
  OK
}
