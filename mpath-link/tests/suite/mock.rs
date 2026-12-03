//! `InMemory` mock backend built on `mpath-link` value types and `AsyncLink`,
//! proving the trait surface is dependency-free and ergonomic without atomics.

use std::{
  cell::{Cell, RefCell},
  collections::VecDeque,
  future::Future,
  io::{Error as IoError, ErrorKind},
  pin::pin,
  rc::Rc,
  task::{Context, Poll, Waker},
};

use aok::{OK, Void};
use mpath_link::{
  AsyncLink, Error, LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta, OwnedBuf, Result,
};

const QUEUE_CAP: usize = 4;
const MTU: u16 = 576;

fn block_on_ready<F: Future>(fut: F) -> F::Output {
  let waker = Waker::noop();
  let mut cx = Context::from_waker(waker);
  let mut fut = pin!(fut);
  match fut.as_mut().poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => panic!("in-memory future unexpectedly yielded Pending"),
  }
}

#[derive(Clone, Debug)]
struct Pkt {
  src: LinkAddr,
  data: Vec<u8>,
}

struct InMemory {
  meta: LinkMeta,
  rx: Rc<RefCell<VecDeque<Pkt>>>,
  peer_rx: Rc<RefCell<VecDeque<Pkt>>>,
  closed: Cell<bool>,
}

impl InMemory {
  fn new(id: LinkId, rx: Rc<RefCell<VecDeque<Pkt>>>, peer_rx: Rc<RefCell<VecDeque<Pkt>>>) -> Self {
    let mut meta = LinkMeta {
      id,
      kind: LinkKind::InMemory,
      caps: LinkCaps::LOCAL_ONLY,
      mtu: MTU,
      gso_max_seg: 1,
      local: LinkAddr::unspec(LinkKind::InMemory),
    };
    meta.local.port_hint = id.0 as u16;
    Self {
      meta,
      rx,
      peer_rx,
      closed: Cell::new(false),
    }
  }

  fn pair(a: LinkId, b: LinkId) -> (Self, Self) {
    let q_a = Rc::new(RefCell::new(VecDeque::new()));
    let q_b = Rc::new(RefCell::new(VecDeque::new()));
    let x = Self::new(a, q_a.clone(), q_b.clone());
    let y = Self::new(b, q_b, q_a);
    (x, y)
  }

  fn close(&self) {
    self.closed.set(true);
    self.rx.borrow_mut().clear();
  }
}

impl AsyncLink<Vec<u8>> for InMemory {
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, _dst: &LinkAddr, buf: Vec<u8>) -> (Result<usize>, Vec<u8>) {
    if self.closed.get() {
      return (Err(Error::Closed), buf);
    }
    if buf.len() > usize::from(MTU) {
      return (
        Err(Error::MsgTooLarge {
          max: usize::from(MTU),
          got: buf.len(),
        }),
        buf,
      );
    }
    let mut rx = self.peer_rx.borrow_mut();
    if rx.len() >= QUEUE_CAP {
      return (Err(Error::Io(IoError::from(ErrorKind::WouldBlock))), buf);
    }
    let len = buf.len();
    rx.push_back(Pkt {
      src: self.meta.local,
      data: buf.clone(),
    });
    (Ok(len), buf)
  }

  async fn recv_from(&self, mut buf: Vec<u8>) -> (Result<(usize, LinkAddr)>, Vec<u8>) {
    if self.closed.get() {
      return (Err(Error::Closed), buf);
    }
    let Some(pkt) = self.rx.borrow_mut().pop_front() else {
      return (Err(Error::Io(IoError::from(ErrorKind::WouldBlock))), buf);
    };
    OwnedBuf::clear(&mut buf);
    buf.extend_from_slice(&pkt.data);
    (Ok((pkt.data.len(), pkt.src)), buf)
  }
}

fn next_id() -> LinkId {
  thread_local! {
    static SEQ: Cell<u32> = const { Cell::new(1) };
  }
  SEQ.with(|seq| {
    let cur = seq.get();
    seq.set(cur + 1);
    LinkId(cur)
  })
}

#[test]
fn send_recv_roundtrip_with_source_meta() -> Void {
  let (a, b) = InMemory::pair(next_id(), next_id());
  assert_ne!(a.meta().local, b.meta().local);
  assert_eq!(b.meta().kind, LinkKind::InMemory);

  let (res, returned) = block_on_ready(a.send_to(&b.meta().local, b"ping".to_vec()));
  assert_eq!(res?, 4);
  assert_eq!(returned, b"ping");

  let (res, out) = block_on_ready(b.recv_from(Vec::with_capacity(16)));
  let (len, src) = res?;
  assert_eq!(len, 4);
  assert_eq!(&out[..len], b"ping");
  assert_eq!(src, a.meta().local);
  OK
}

#[test]
fn queue_backpressure_and_close_behave_cleanly() -> Void {
  let (a, b) = InMemory::pair(next_id(), next_id());
  let dst = *b.meta();
  for i in 0..QUEUE_CAP {
    let (res, _) = block_on_ready(a.send_to(&dst.local, vec![i as u8]));
    assert_eq!(res?, 1);
  }
  let (full, _) = block_on_ready(a.send_to(&dst.local, b"overflow".to_vec()));
  assert!(matches!(full, Err(err) if err.is_would_block()));

  let (res, _) = block_on_ready(b.recv_from(Vec::with_capacity(8)));
  assert_eq!(res?.0, 1);

  a.close();
  assert!(matches!(
    block_on_ready(a.send_to(&dst.local, b"x".to_vec())).0,
    Err(Error::Closed)
  ));
  assert!(matches!(
    block_on_ready(a.recv_from(Vec::with_capacity(8))).0,
    Err(Error::Closed)
  ));

  let big = vec![0u8; MTU as usize + 1];
  let (res, _) = block_on_ready(b.send_to(&a.meta().local, big.clone()));
  assert!(matches!(res, Err(Error::MsgTooLarge { got, .. }) if got == big.len()));
  OK
}

#[test]
fn owned_buf_vec_edge_cases_never_panic() -> Void {
  let mut buf = Vec::new();
  assert!(OwnedBuf::try_copy_from(&mut buf, b"abcdef"));
  assert_eq!(OwnedBuf::as_slice(&buf), b"abcdef");

  // Out-of-bounds and inverted ranges clamp safely instead of aborting.
  OwnedBuf::copy_within_front(&mut buf, 2, 100);
  assert_eq!(OwnedBuf::as_slice(&buf), b"cdef");
  OwnedBuf::copy_within_front(&mut buf, 0, 3);
  assert_eq!(OwnedBuf::as_slice(&buf), b"cde");
  OwnedBuf::copy_within_front(&mut buf, 4, 1);
  assert!(OwnedBuf::is_empty(&buf));

  // `advance` handles zero and oversized steps safely.
  assert!(OwnedBuf::try_copy_from(&mut buf, b"xyz"));
  OwnedBuf::advance(&mut buf, 0);
  assert_eq!(OwnedBuf::as_slice(&buf), b"xyz");
  OwnedBuf::advance(&mut buf, 99);
  assert!(OwnedBuf::is_empty(&buf));

  // `prepend` handles empty prefix, empty buffer, and non-empty buffer.
  assert!(OwnedBuf::prepend(&mut buf, b""));
  assert!(OwnedBuf::is_empty(&buf));
  assert!(OwnedBuf::prepend(&mut buf, b"tail"));
  assert_eq!(OwnedBuf::as_slice(&buf), b"tail");
  assert!(OwnedBuf::prepend(&mut buf, b"head-"));
  assert_eq!(OwnedBuf::as_slice(&buf), b"head-tail");

  // Capacity overflow returns `false` instead of aborting.
  assert!(!OwnedBuf::ensure_cap(&mut buf, usize::MAX));
  assert!(OwnedBuf::try_copy_from(&mut buf, b""));
  assert!(OwnedBuf::is_empty(&buf));
  OK
}
