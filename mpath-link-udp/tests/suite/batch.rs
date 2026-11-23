//! Batch `try_send_batch` / `try_recv_batch` across a 2-port pool.

use aok::{OK, Void};
use mpath_link::{DatagramLink, LinkId, LinkKind, RxSlot};
use mpath_link_udp::UdpLink;

use super::util::{MTU, bind_cfg, dst4, wait_recv_batch};

const PORT_LI_RX: [u16; 2] = [43510, 43511];
const PORT_TX: u16 = 43520;
/// More slots than packets proves trailing slots stay untouched.
const SLOT_CNT: usize = 8;
const PKT_CNT: usize = 5;

#[test]
fn send_batch_recv_batch_roundtrip() -> Void {
  let mut rx = UdpLink::bind(&bind_cfg(&PORT_LI_RX), LinkId(5), LinkKind::UdpV4)?;
  let mut tx = UdpLink::bind(&bind_cfg(&[PORT_TX]), LinkId(6), LinkKind::UdpV4)?;
  let pkt_li: [&[u8]; PKT_CNT] = [b"one", b"two-two", b"3", b"four-four", b"five!five"];
  let dst = dst4(PORT_LI_RX[0]);
  assert_eq!(tx.try_send_batch(&dst, &pkt_li)?, PKT_CNT);

  let mut buf_li = [[0u8; MTU]; SLOT_CNT];
  let mut slot_li: Vec<_> = buf_li.iter_mut().map(|b| RxSlot::new(b)).collect();
  assert_eq!(wait_recv_batch(&mut rx, &mut slot_li, PKT_CNT), PKT_CNT);
  for (i, slot) in slot_li.iter().take(PKT_CNT).enumerate() {
    assert_eq!(&slot.buf[..slot.meta.len], pkt_li[i]);
    // Kernel-chosen source ip is not the wildcard meta ip; the source port
    // is the tx pool's only port.
    assert_eq!(slot.src.port_hint, PORT_TX);
    assert_eq!(slot.meta.len, pkt_li[i].len());
    assert_eq!(slot.meta.stride, slot.meta.len);
  }
  // Untouched trailing slot keeps its placeholder state.
  let tail = &slot_li[PKT_CNT];
  assert_eq!(tail.meta.len, 0);
  assert_eq!(tail.src.kind, LinkKind::Custom);

  // Drained: the next batch sees nothing.
  assert_eq!(rx.try_recv_batch(&mut slot_li)?, 0);
  OK
}
