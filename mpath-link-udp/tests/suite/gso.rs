//! GSO sends: kernel `UDP_SEGMENT` where available, software split
//! elsewhere; the flow data must survive either path byte-identical.
//! Kernel receive coalescing (macOS GRO) may merge the segments back into
//! one datagram, so the receiver reassembles without boundary assumptions.

use aok::{OK, Void};
use mpath_link::{DatagramLink, Error as LinkError, LinkCaps, LinkId, LinkKind, RxSlot};
use mpath_link_udp::{GSO_MAX_SEG, UdpLink};

use super::util::{MTU, bind_cfg, dst4, wait_recv_batch};

const PORT_RX: u16 = 43610;
const PORT_TX: u16 = 43620;
/// 3000-byte flow split into 1000-byte segments.
const SEG_LEN: u16 = 1000;
const FLOW_LEN: usize = 3000;
const SEG_CNT: usize = 3;

#[test]
fn gso_send_integrity_and_caps() -> Void {
  let mut rx = UdpLink::bind(&bind_cfg(&[PORT_RX]), LinkId(7), LinkKind::UdpV4)?;
  let mut tx = UdpLink::bind(&bind_cfg(&[PORT_TX]), LinkId(8), LinkKind::UdpV4)?;

  // Advertised caps must match the runtime probe.
  let gso = tx.pool().gso_on();
  assert_eq!(tx.meta().caps.contains(LinkCaps::GSO), gso);
  assert_eq!(tx.meta().gso_max_seg, if gso { GSO_MAX_SEG } else { 1 });

  let flow: Vec<u8> = (0..FLOW_LEN).map(|i| i as u8).collect();
  let segs = tx.try_send_gso(&dst4(PORT_RX), &flow, SEG_LEN)?;
  assert_eq!(segs, SEG_CNT);

  let mut buf_li = [[0u8; MTU]; SEG_CNT];
  let mut slot_li: Vec<_> = buf_li.iter_mut().map(|b| RxSlot::new(b)).collect();
  assert_eq!(wait_recv_batch(&mut rx, &mut slot_li, SEG_CNT), SEG_CNT);
  let mut got = Vec::with_capacity(FLOW_LEN);
  for slot in &slot_li[..SEG_CNT] {
    assert!(slot.meta.len > 0 && slot.meta.len <= usize::from(SEG_LEN));
    got.extend_from_slice(&slot.buf[..slot.meta.len]);
  }
  assert_eq!(got, flow);

  // seg_len 0 and beyond-mtu are rejected without side effects.
  assert!(matches!(
    tx.try_send_gso(&dst4(PORT_RX), &flow, 0),
    Err(LinkError::SegLen)
  ));
  assert!(matches!(
    tx.try_send_gso(&dst4(PORT_RX), &flow, u16::MAX),
    Err(LinkError::SegLen)
  ));
  OK
}
