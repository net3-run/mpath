use std::{
  cell::RefCell,
  collections::VecDeque,
  future::Future,
  pin::pin,
  ptr,
  rc::Rc,
  task::{Context, Poll, RawWaker, RawWakerVTable, Waker},
};

use aok::{OK, Void};
use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_ctl::{
  ControlBootstrap, ControlChannel, ControlMsg, EndpointKind, Error, NS_CUSTOM, NS_PUNCH,
  NS_PUNCH_CONE, NS_PUNCH_SYM, NS_PUNCH_TCP, NS_SESSION, PeerEndpoint, Result,
};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

fn noop_waker() -> Waker {
  const VTABLE: RawWakerVTable =
    RawWakerVTable::new(|p| RawWaker::new(p, &VTABLE), |_| {}, |_| {}, |_| {});
  // SAFETY: no-op vtable with dangling null data is never dereferenced.
  unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) }
}

fn block_ready<F: Future>(fut: F) -> F::Output {
  let waker = noop_waker();
  let mut cx = Context::from_waker(&waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => panic!("in-memory control future unexpectedly pending"),
  }
}

struct MemChannel {
  remote: PeerEndpoint,
  tx: Rc<RefCell<VecDeque<ControlMsg>>>,
  rx: Rc<RefCell<VecDeque<ControlMsg>>>,
}

impl ControlChannel for MemChannel {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.remote
  }

  async fn send(&self, msg: &ControlMsg) -> Result<()> {
    self.tx.borrow_mut().push_back(msg.clone());
    Ok(())
  }

  async fn recv(&self) -> Result<ControlMsg> {
    self.rx.borrow_mut().pop_front().ok_or(Error::Closed)
  }

  async fn close(&self) -> Result<()> {
    Ok(())
  }
}

struct MemBootstrap {
  accept_q: Rc<RefCell<VecDeque<MemChannel>>>,
}

impl ControlBootstrap for MemBootstrap {
  type Channel = MemChannel;

  async fn connect(&self, peer: &PeerEndpoint) -> Result<Self::Channel> {
    let a_to_b = Rc::new(RefCell::new(VecDeque::new()));
    let b_to_a = Rc::new(RefCell::new(VecDeque::new()));
    let srv_side = MemChannel {
      remote: PeerEndpoint::yggdrasil(b"node-a"),
      tx: Rc::clone(&b_to_a),
      rx: Rc::clone(&a_to_b),
    };
    self.accept_q.borrow_mut().push_back(srv_side);
    Ok(MemChannel {
      remote: peer.clone(),
      tx: a_to_b,
      rx: b_to_a,
    })
  }

  async fn accept(&self) -> Result<Self::Channel> {
    self.accept_q.borrow_mut().pop_front().ok_or(Error::Closed)
  }
}

#[test]
fn codec_and_namespaces_roundtrip() -> Void {
  for ep in [
    PeerEndpoint::direct(b"1.2.3.4:5000"),
    PeerEndpoint::relay(b"relay-a"),
    PeerEndpoint::yggdrasil(b"200:abcd::1"),
    PeerEndpoint::mycelium(b"400:1234::1"),
    PeerEndpoint::veilid(b"VLD0:xyz"),
    PeerEndpoint::ssh(b"root@198.51.100.1:22"),
    PeerEndpoint::new(EndpointKind::Custom(9), b"custom".to_vec()),
  ] {
    let mut buf = [0u8; 256];
    let len = {
      let mut w = Writer::new(&mut buf);
      ep.encode(&mut w)?;
      w.position()
    };
    let mut r = Reader::new(&buf[..len]);
    let decoded = PeerEndpoint::decode(&mut r)?;
    assert_eq!(decoded, ep);
    assert!(r.is_empty());
  }

  let msg = ControlMsg::new(0x0201, 42, vec![1, 2, 3, 4]);
  assert!(msg.in_namespace(&NS_PUNCH_CONE));
  assert!(!msg.in_namespace(&NS_SESSION));
  assert!(!msg.in_namespace(&NS_PUNCH));
  assert!(!msg.in_namespace(&NS_PUNCH_SYM));
  assert!(!msg.in_namespace(&NS_PUNCH_TCP));
  assert!(!msg.in_namespace(&NS_CUSTOM));

  let mut buf = [0u8; 256];
  let len = {
    let mut w = Writer::new(&mut buf);
    msg.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(ControlMsg::decode(&mut r)?, msg);
  OK
}

#[test]
fn mem_bootstrap_exchanges_control_msg() -> Void {
  let bs = MemBootstrap {
    accept_q: Rc::new(RefCell::new(VecDeque::new())),
  };
  let peer = PeerEndpoint::veilid(b"peer-b");
  let cli = block_ready(bs.connect(&peer))?;
  let srv = block_ready(bs.accept())?;

  assert_eq!(cli.remote_endpoint(), &peer);
  let outbound = ControlMsg::new(0x0101, 7, vec![0xAA, 0xBB]);
  block_ready(cli.send(&outbound))?;
  let inbound = block_ready(srv.recv())?;
  assert_eq!(inbound, outbound);
  block_ready(cli.close())?;
  block_ready(srv.close())?;
  OK
}
