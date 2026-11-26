use std::{
  cell::RefCell,
  collections::VecDeque,
  future::{Future, poll_fn},
  pin::pin,
  ptr,
  rc::Rc,
  task::{Context, Poll, RawWaker, RawWakerVTable, Waker},
};

use aok::{OK, Void};
use mpath_link::{
  AsyncLink, Error as LinkError, LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta,
  Result as LinkResult,
};
use mpath_link_relay::{ChannelDataHdr, PushOutcome, RelayLink, RelayQueue};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: no-op vtable never dereferences its data pointer.
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => panic!("unexpected pending future in relay unit test"),
  }
}

type PktQueue = Rc<RefCell<VecDeque<(LinkAddr, Vec<u8>)>>>;

struct MockRelayPipe {
  meta: LinkMeta,
  tx: PktQueue,
  rx: PktQueue,
}

impl AsyncLink<Vec<u8>> for MockRelayPipe {
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, dst: &LinkAddr, buf: Vec<u8>) -> (LinkResult<usize>, Vec<u8>) {
    self.tx.borrow_mut().push_back((*dst, buf.clone()));
    (Ok(buf.len()), buf)
  }

  async fn recv_from(&self, mut buf: Vec<u8>) -> (LinkResult<(usize, LinkAddr)>, Vec<u8>) {
    let popped = poll_fn(|_| Poll::Ready(self.rx.borrow_mut().pop_front())).await;
    if let Some((src, data)) = popped {
      buf.clear();
      buf.extend_from_slice(&data);
      (Ok((data.len(), src)), buf)
    } else {
      (Err(LinkError::Closed), buf)
    }
  }
}

fn udp_addr(ip: [u8; 4], port: u16) -> LinkAddr {
  let mut a = LinkAddr::unspec(LinkKind::UdpV4);
  a.ip[12..16].copy_from_slice(&ip);
  a.port_hint = port;
  a
}

#[test]
fn channel_data_multiplex_and_drop_oldest_queue() -> Void {
  let hdr = ChannelDataHdr {
    channel: 0x4005,
    len: 12,
  };
  let mut raw = [0u8; 4];
  assert_eq!(hdr.encode_to(&mut raw)?, 4);

  let q_ab = Rc::new(RefCell::new(VecDeque::new()));
  let q_ba = Rc::new(RefCell::new(VecDeque::new()));
  let relay_addr = udp_addr([203, 0, 113, 99], 3478);
  let peer_addr = udp_addr([10, 1, 0, 2], 5000);

  let pipe_a = MockRelayPipe {
    meta: LinkMeta {
      id: LinkId(0),
      kind: LinkKind::UdpV4,
      caps: LinkCaps::NONE,
      mtu: 1472,
      gso_max_seg: 1,
      local: udp_addr([10, 1, 0, 1], 4000),
    },
    tx: Rc::clone(&q_ab),
    rx: Rc::clone(&q_ba),
  };
  let pipe_b = MockRelayPipe {
    meta: LinkMeta {
      id: LinkId(1),
      kind: LinkKind::UdpV4,
      caps: LinkCaps::NONE,
      mtu: 1472,
      gso_max_seg: 1,
      local: peer_addr,
    },
    tx: q_ba,
    rx: q_ab,
  };

  let relay_a = RelayLink::new(pipe_a, relay_addr, peer_addr, 0x4001);
  let relay_b = RelayLink::new(pipe_b, relay_addr, peer_addr, 0x4001);
  assert!(relay_a.meta().caps.contains(LinkCaps::MULTIPLEX_RELAY));
  assert_eq!(relay_a.meta().mtu, 1468);

  // Inject foreign channel frame first; `relay_b` must skip non-matching channel cleanly.
  let foreign = vec![0x40, 0x02, 0x00, 0x03, 1, 2, 3];
  relay_b
    .inner()
    .rx
    .borrow_mut()
    .push_back((relay_addr, foreign));

  let payload = b"relay-mpath-payload";
  let (sent_res, _) = block_ready(relay_a.send_to(&peer_addr, payload.to_vec()));
  assert_eq!(sent_res?, payload.len());

  let (rx_res, rx_buf) = block_ready(relay_b.recv_from(Vec::with_capacity(256)));
  let (rx_len, rx_src) = rx_res?;
  assert_eq!(&rx_buf[..rx_len], payload);
  assert_eq!(rx_src, peer_addr);

  // Bounded drop-oldest queue evicts stale items before exceeding capacity.
  let mut rq = RelayQueue::new(2, 100);
  assert_eq!(rq.push_drop_oldest(40, "a"), PushOutcome::Enqueued);
  assert_eq!(rq.push_drop_oldest(40, "b"), PushOutcome::Enqueued);
  assert_eq!(rq.push_drop_oldest(40, "c"), PushOutcome::EvictedOldest);
  assert_eq!(rq.pop(), Some("b"));
  assert_eq!(rq.pop(), Some("c"));
  assert_eq!(rq.pop(), None);
  OK
}
