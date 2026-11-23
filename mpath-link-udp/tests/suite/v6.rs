//! IPv6 loopback and dual-stack cross-family paths; the v6-only scenario
//! skips cleanly when the kernel has IPv6 disabled.

use aok::{OK, Void};
use mpath_link::{DatagramLink, LinkId, LinkKind};
use mpath_link_udp::UdpLink;

use super::util::{MTU, bind_cfg, dst4, dst6, wait_recv};

const PORT_V6: u16 = 43710;
const PORT_RX_DUAL: u16 = 43730;
const PORT_TX_V4: u16 = 43740;

#[test]
fn ipv6_loopback_self_send() -> Void {
  // Kernel without IPv6: the family is optional, skipping is success.
  let Ok(mut link) = UdpLink::bind(&bind_cfg(&[PORT_V6]), LinkId(9), LinkKind::UdpV6) else {
    log::info!("ipv6 unavailable, skipping");
    return OK;
  };
  assert_eq!(link.pool().port_cnt(), 1);
  assert_eq!(link.try_send(&dst6(PORT_V6), b"v6-hi")?, 5);
  let mut buf = [0u8; MTU];
  let Some((len, src, _)) = wait_recv(&mut link, &mut buf) else {
    return aok::err!("v6 loopback lost the datagram");
  };
  assert_eq!(&buf[..len], b"v6-hi");
  // Wildcard bind keeps :: in meta; the kernel loopback source is ::1 with
  // the bound port.
  assert_eq!(src.port_hint, PORT_V6);
  OK
}

#[test]
fn dual_stack_cross_family() -> Void {
  // Dual-mode bind prefers one v6 socket with V6ONLY off, degrading to a
  // v4 socket when the platform lacks IPv6; either way v4 traffic flows.
  let mut rx = UdpLink::bind(&bind_cfg(&[PORT_RX_DUAL]), LinkId(10), LinkKind::UdpDual)?;
  let mut tx = UdpLink::bind(&bind_cfg(&[PORT_TX_V4]), LinkId(11), LinkKind::UdpV4)?;
  // One port yields one socket, except the v4+v6 pair fallback which yields
  // two; both must be >= 1.
  assert!(rx.pool().port_cnt() >= 1);

  // Plain v4 datagram lands on the dual-mode socket.
  assert_eq!(tx.try_send(&dst4(PORT_RX_DUAL), b"dual-v4")?, 7);
  let mut buf = [0u8; MTU];
  let Some((len, src, _)) = wait_recv(&mut rx, &mut buf) else {
    return aok::err!("dual socket lost the v4 datagram");
  };
  assert_eq!(&buf[..len], b"dual-v4");
  assert_eq!(src.port_hint, PORT_TX_V4);

  // Reverse direction: the dual socket reaches the v4 peer, either through
  // a v4-mapped send or its degraded native v4 socket.
  assert_eq!(rx.try_send(&dst4(PORT_TX_V4), b"dual-v6")?, 7);
  let Some((len, src, _)) = wait_recv(&mut tx, &mut buf) else {
    return aok::err!("v4 peer lost the dual-socket datagram");
  };
  assert_eq!(&buf[..len], b"dual-v6");
  assert_eq!(src.port_hint, PORT_RX_DUAL);
  OK
}
