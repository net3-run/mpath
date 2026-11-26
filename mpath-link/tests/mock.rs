//! `InMemory` mock backend built only on `mpath-link` value types and
//! traits: proofs that the trait surface is object-safe, dependency-free and
//! expressive enough for a third-party transport.

use std::{
  cell::RefCell,
  collections::VecDeque,
  io::{Error as IoError, ErrorKind},
  rc::Rc,
  sync::atomic::{AtomicU32, Ordering},
};

use aok::{OK, Void};
use mpath_link::{
  DatagramLink, Error, LinkAddr, LinkCaps, LinkFactory, LinkId, LinkKind, LinkMeta, LinkRecvMeta,
  PollFd, Result, RxSlot,
};

/// Bounded queue depth; a full queue models backpressure as `WouldBlock`.
const QUEUE_CAP: usize = 4;
const MTU: u16 = 576;

#[derive(Clone, Debug)]
struct Pkt {
  src: LinkAddr,
  data: Vec<u8>,
}

struct InMemory {
  meta: LinkMeta,
  /// Datagrams waiting for `try_recv`.
  rx: Rc<RefCell<VecDeque<Pkt>>>,
  /// Receive queue of the peer this link sends into.
  peer_rx: Rc<RefCell<VecDeque<Pkt>>>,
  closed: bool,
}

impl InMemory {
  fn new(id: LinkId, rx: Rc<RefCell<VecDeque<Pkt>>>, peer_rx: Rc<RefCell<VecDeque<Pkt>>>) -> Self {
    let mut meta = LinkMeta {
      id,
      kind: LinkKind::InMemory,
      caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV | LinkCaps::LOCAL_ONLY,
      mtu: MTU,
      gso_max_seg: 1,
      local: LinkAddr::unspec(LinkKind::InMemory),
    };
    meta.local.port_hint = id.0 as u16;
    Self {
      meta,
      rx,
      peer_rx,
      closed: false,
    }
  }

  fn fresh_queue() -> Rc<RefCell<VecDeque<Pkt>>> {
    Rc::new(RefCell::new(VecDeque::new()))
  }

  /// Standalone link: receives nothing, sends drop into a dead queue.
  fn standalone(id: LinkId) -> Self {
    Self::new(id, Self::fresh_queue(), Self::fresh_queue())
  }

  /// Cross-connected pair: `a` sends into `b`'s queue and vice versa.
  fn pair(a: LinkId, b: LinkId) -> (Self, Self) {
    let q_a = Self::fresh_queue();
    let q_b = Self::fresh_queue();
    let x = Self::new(a, q_a.clone(), q_b.clone());
    let y = Self::new(b, q_b, x.rx.clone());
    (x, y)
  }

  fn would_block() -> Error {
    Error::Io(IoError::from(ErrorKind::WouldBlock))
  }
}

impl DatagramLink for InMemory {
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  fn poll_fd(&self) -> Option<PollFd> {
    None
  }

  fn try_send(&mut self, _dst: &LinkAddr, pkt: &[u8]) -> Result<usize> {
    if self.closed {
      return Err(Error::Closed);
    }
    if pkt.len() > usize::from(MTU) {
      return Err(Error::MsgTooLarge {
        max: usize::from(MTU),
        got: pkt.len(),
      });
    }
    let mut rx = self.peer_rx.borrow_mut();
    if rx.len() >= QUEUE_CAP {
      return Err(Self::would_block());
    }
    rx.push_back(Pkt {
      src: self.meta.local,
      data: pkt.to_vec(),
    });
    Ok(pkt.len())
  }

  fn try_recv(&mut self, buf: &mut [u8]) -> Result<Option<(usize, LinkAddr, LinkRecvMeta)>> {
    if self.closed {
      return Err(Error::Closed);
    }
    let mut rx = self.rx.borrow_mut();
    let Some(pkt) = rx.pop_front() else {
      return Ok(None);
    };
    let len = pkt.data.len().min(buf.len());
    buf[..len].copy_from_slice(&pkt.data[..len]);
    Ok(Some((
      len,
      pkt.src,
      LinkRecvMeta {
        len,
        stride: len,
        ecn: 0,
      },
    )))
  }

  fn close(&mut self) {
    self.closed = true;
    self.rx.borrow_mut().clear();
  }
}

/// Factory proof: third-party backends can construct links through the trait
/// alone, here standing in for a future `net3-mp` backend registry.
struct InMemoryFactory;

impl LinkFactory for InMemoryFactory {
  type Link = InMemory;

  fn create(&self, id: LinkId, _local: &LinkAddr) -> Result<InMemory> {
    Ok(InMemory::standalone(id))
  }
}

fn next_id() -> LinkId {
  static SEQ: AtomicU32 = AtomicU32::new(1);
  LinkId(SEQ.fetch_add(1, Ordering::Relaxed))
}

#[test]
fn send_recv_roundtrip_with_source_meta() -> Void {
  let (mut a, mut b) = InMemory::pair(next_id(), next_id());
  assert_ne!(a.meta().local, b.meta().local);
  assert_eq!(b.meta().kind, LinkKind::InMemory);

  let sent = a.try_send(&b.meta().local, b"ping")?;
  assert_eq!(sent, 4);

  let mut buf = [0u8; 16];
  let Some((len, src, meta)) = b.try_recv(&mut buf)? else {
    return aok::err!("empty queue");
  };
  assert_eq!(len, 4);
  assert_eq!(&buf[..len], b"ping");
  assert_eq!(src, a.meta().local);
  assert_eq!(meta.len, 4);
  assert_eq!(meta.stride, 4);
  OK
}

#[test]
fn empty_recv_is_none_and_poll_fd_absent() -> Void {
  let (a, mut b) = InMemory::pair(next_id(), next_id());
  let mut buf = [0u8; 8];
  assert!(b.try_recv(&mut buf).unwrap().is_none());
  assert_eq!(a.poll_fd(), None);
  OK
}

#[test]
fn batch_send_and_recv_via_dyn_link() -> Void {
  let (mut a, mut b) = InMemory::pair(next_id(), next_id());
  let dst = *b.meta();

  let dyn_a: &mut dyn DatagramLink = &mut a;
  let sent = dyn_a.try_send_batch(&dst.local, &[b"p1", b"pkt-two", b"three"])?;
  assert_eq!(sent, 3);

  let mut b0 = [0u8; 8];
  let mut b1 = [0u8; 8];
  let mut b2 = [0u8; 8];
  let mut b3 = [0u8; 8];
  let mut slots = [
    RxSlot::new(&mut b0),
    RxSlot::new(&mut b1),
    RxSlot::new(&mut b2),
    RxSlot::new(&mut b3),
  ];
  let dyn_b: &mut dyn DatagramLink = &mut b;
  let cnt = dyn_b.try_recv_batch(&mut slots)?;
  assert_eq!(cnt, 3);
  assert_eq!(slots[0].meta.len, 2);
  assert_eq!(&slots[0].buf[..2], b"p1");
  assert_eq!(&slots[1].buf[..7], b"pkt-two");
  assert_eq!(&slots[2].buf[..5], b"three");
  for slot in &slots[..3] {
    assert_eq!(slot.src, a.meta().local);
  }
  assert!(slots[3].meta.len == 0 && slots[3].src.kind == LinkKind::Custom);
  OK
}

#[test]
fn queue_backpressure_reports_would_block() -> Void {
  let (mut a, mut b) = InMemory::pair(next_id(), next_id());
  let dst = *b.meta();
  for i in 0..QUEUE_CAP {
    assert_eq!(a.try_send(&dst.local, &[i as u8])?, 1);
  }
  let full = a.try_send(&dst.local, b"overflow");
  assert!(matches!(full, Err(err) if err.is_would_block()));

  // Batch send stops with a short count once the queue fills again.
  let mut buf0 = [0u8; 8];
  let mut buf1 = [0u8; 8];
  let mut slots = [RxSlot::new(&mut buf0), RxSlot::new(&mut buf1)];
  assert_eq!(b.try_recv_batch(&mut slots)?, 2);
  assert_eq!(a.try_send_batch(&dst.local, &[b"x", b"y", b"z"])?, 2);

  // Drain everything and prove emptiness.
  let mut got = 0;
  let mut buf = [0u8; 8];
  while b.try_recv(&mut buf)?.is_some() {
    got += 1;
  }
  assert_eq!(got, 4);
  OK
}

#[test]
fn close_is_idempotent_and_fails_closed() -> Void {
  let (mut a, mut b) = InMemory::pair(next_id(), next_id());
  assert_eq!(a.try_send(&b.meta().local, b"bye")?, 3);
  a.close();
  a.close();
  let mut buf = [0u8; 8];
  assert!(matches!(
    a.try_send(&b.meta().local, b"x"),
    Err(Error::Closed)
  ));
  assert!(matches!(a.try_recv(&mut buf), Err(Error::Closed)));

  // The datagram already in flight still drains on the peer.
  let Some((len, ..)) = b.try_recv(&mut buf)? else {
    return aok::err!("lost in-flight packet");
  };
  assert_eq!(len, 3);
  OK
}

#[test]
fn msg_too_large_is_reported() -> Void {
  let (mut a, b) = InMemory::pair(next_id(), next_id());
  let big = [0u8; MTU as usize + 1];
  let err = a.try_send(&b.meta().local, &big).unwrap_err();
  assert!(matches!(err, Error::MsgTooLarge { got, .. } if got == big.len()));
  OK
}

#[test]
fn factory_creates_standalone_links() -> Void {
  let factory = InMemoryFactory;
  let mut link = factory.create(next_id(), &LinkAddr::unspec(LinkKind::InMemory))?;
  assert_eq!(link.meta().kind, LinkKind::InMemory);
  let mut buf = [0u8; 8];
  assert!(link.try_recv(&mut buf).unwrap().is_none());
  OK
}
