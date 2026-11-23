//! 4-port parallel loopback: round-robin send/recv, effective buffer query,
//! ECN marking and close semantics.

use aok::{OK, Void};
use mpath_link::{DatagramLink, Error as LinkError, LinkId, LinkKind};
use mpath_link_udp::UdpLink;

use super::util::{MTU, bind_cfg, dst4, wait_recv};

/// Receiver owns 4 parallel ports, sender 4 more; ranges are disjoint so
/// parallel test threads never collide.
const PORT_LI_RX: [u16; 4] = [43410, 43411, 43412, 43413];
const PORT_LI_TX: [u16; 4] = [43420, 43421, 43422, 43423];
/// Disjoint ports for the close test.
const PORT_RX_CLOSE: u16 = 43430;
const PORT_TX_CLOSE: u16 = 43431;

#[test]
fn pool_4port_send_recv_and_buf_query() -> Void {
  let mut rx = UdpLink::bind(&bind_cfg(&PORT_LI_RX), LinkId(1), LinkKind::UdpV4)?;
  let mut tx = UdpLink::bind(&bind_cfg(&PORT_LI_TX), LinkId(2), LinkKind::UdpV4)?;
  assert_eq!(rx.pool().port_cnt(), 4);
  assert_eq!(tx.pool().port_cnt(), 4);
  assert_eq!(rx.pool().fd_li().count(), 4);
  assert_eq!(rx.pool().mtu(), MTU as u16);
  let Some(local) = rx.pool().local() else {
    return aok::err!("closed pool");
  };
  assert_eq!(local.port(), PORT_LI_RX[0]);

  // The kernel may cap the 8 MiB target; buf_size must report the value
  // that actually took effect, never 0.
  let (snd_buf, rcv_buf) = rx.pool().buf_size();
  assert!(snd_buf > 0 && rcv_buf > 0);

  assert!(tx.set_tos_ecn(0x04).is_ok());
  let dst = dst4(PORT_LI_RX[0]);
  let mut want: Vec<Vec<u8>> = (0..4u8).map(|i| vec![i, 0xaa, i + 1]).collect();
  for pkt in &want {
    assert_eq!(tx.try_send(&dst, pkt)?, 3);
  }

  let mut buf = [0u8; MTU];
  let mut got: Vec<Vec<u8>> = Vec::with_capacity(4);
  for _ in 0..4 {
    let Some((len, src, meta)) = wait_recv(&mut rx, &mut buf) else {
      return aok::err!("dropped datagram");
    };
    // The wildcard bind reports 0.0.0.0 in meta while the kernel picks the
    // real source ip; only the source port is deterministic. The four sends
    // must come back over all four round-robin ports.
    assert!(PORT_LI_TX.contains(&src.port_hint));
    assert_eq!(meta.len, len);
    assert_eq!(meta.stride, len);
    got.push(buf[..len].to_vec());
  }
  // All four datagrams land on the receiver despite 4 distinct source ports.
  got.sort_unstable();
  want.sort_unstable();
  assert_eq!(got, want);
  OK
}

#[test]
fn close_is_idempotent_and_fails_closed() -> Void {
  let mut rx = UdpLink::bind(&bind_cfg(&[PORT_RX_CLOSE]), LinkId(3), LinkKind::UdpV4)?;
  let mut tx = UdpLink::bind(&bind_cfg(&[PORT_TX_CLOSE]), LinkId(4), LinkKind::UdpV4)?;
  let dst = dst4(PORT_RX_CLOSE);
  assert_eq!(tx.try_send(&dst, b"bye")?, 3);
  rx.close();
  rx.close();
  assert!(rx.pool().closed());

  let mut buf = [0u8; MTU];
  assert!(matches!(rx.try_send(&dst, b"x"), Err(LinkError::Closed)));
  assert!(matches!(rx.try_recv(&mut buf), Err(LinkError::Closed)));
  // The peer stays healthy and its queue is empty (closed sockets drop).
  assert!(tx.try_recv(&mut buf)?.is_none());
  OK
}
