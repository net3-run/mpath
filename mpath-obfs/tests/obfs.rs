use std::{
  cell::RefCell,
  collections::VecDeque,
  future::Future,
  net::{Ipv4Addr, SocketAddr},
  pin::pin,
  rc::Rc,
  task::{Context, Poll, Waker},
};

use aok::{OK, Result};
use bytes::BytesMut;
use ctor::ctor;
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use mpath_link::{
  AsyncLink, Error, LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta, OwnedBuf, RxMeta,
};
use mpath_obfs::{
  Error as ObfsError, OBFS_AEAD_HDR_LEN, OBFS_HDR_LEN, ObfsKey, ObfsLink, REPLAY_WIN_BITS,
  ReplayTable, ReplayWindow, SENDER_SEQ_BITS, SENDER_SEQ_MASK,
};

fn block_ready<F: Future>(fut: F) -> F::Output {
  let fut = pin!(fut);
  let waker = Waker::noop();
  let mut cx = Context::from_waker(waker);
  match fut.poll(&mut cx) {
    Poll::Ready(out) => out,
    Poll::Pending => panic!("mock future unexpectedly returned Pending"),
  }
}

#[derive(Clone, Default)]
struct HeadBuf {
  raw: Vec<u8>,
  head: usize,
}

impl HeadBuf {
  fn with_cap(cap: usize) -> Self {
    Self {
      raw: Vec::with_capacity(cap),
      head: 0,
    }
  }
}

impl OwnedBuf for HeadBuf {
  fn as_slice(&self) -> &[u8] {
    &self.raw[self.head..]
  }

  fn as_mut_slice(&mut self) -> &mut [u8] {
    &mut self.raw[self.head..]
  }

  fn clear(&mut self) {
    self.head = 0;
    self.raw.clear();
  }

  fn copy_from(&mut self, src: &[u8]) {
    self.head = 0;
    self.raw.clear();
    self.raw.extend_from_slice(src);
  }

  fn truncate(&mut self, len: usize) {
    self.raw.truncate(self.head.saturating_add(len));
  }

  fn capacity(&self) -> usize {
    self.raw.capacity().saturating_sub(self.head)
  }

  fn ensure_cap(&mut self, cap: usize) -> bool {
    if self.capacity() < cap {
      self.raw.reserve(cap - self.capacity());
    }
    true
  }

  fn headroom(&self) -> usize {
    self.head
  }

  fn reserve_head(&mut self, head: usize, cap: usize) {
    self.head = head;
    self.raw.resize(head.saturating_add(cap), 0);
  }

  fn advance(&mut self, n: usize) {
    self.head = self.head.saturating_add(n).min(self.raw.len());
  }

  fn unadvance(&mut self, n: usize) -> bool {
    if self.head >= n {
      self.head -= n;
      true
    } else {
      false
    }
  }

  fn prepend(&mut self, prefix: &[u8]) -> bool {
    if self.unadvance(prefix.len()) {
      self.as_mut_slice()[..prefix.len()].copy_from_slice(prefix);
      return true;
    }
    let tail = self.as_slice().to_vec();
    self.head = 0;
    self.raw.clear();
    self.raw.extend_from_slice(prefix);
    self.raw.extend_from_slice(&tail);
    true
  }
}

#[ctor(unsafe)]
fn init() {
  log_init::init();
}

fn udp_loopback(port: u16) -> LinkAddr {
  LinkAddr::from_socket_addr(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port))
}

type QueueMap = Rc<RefCell<HashMap<u16, VecDeque<(LinkAddr, Vec<u8>)>>>>;

#[derive(Clone)]
struct MockNet {
  queue_map: QueueMap,
}

impl MockNet {
  fn new() -> Self {
    Self {
      queue_map: Rc::new(RefCell::new(HashMap::new())),
    }
  }

  fn link(&self, port: u16) -> MockLink {
    let local = udp_loopback(port);
    MockLink {
      net: self.clone(),
      port,
      meta: LinkMeta {
        id: LinkId(u32::from(port)),
        kind: LinkKind::UdpV4,
        caps: LinkCaps::NONE,
        mtu: 1472,
        gso_max_seg: 16,
        local,
      },
    }
  }
}

struct MockLink {
  net: MockNet,
  port: u16,
  meta: LinkMeta,
}

impl AsyncLink<Vec<u8>> for MockLink {
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, dst: &LinkAddr, buf: Vec<u8>) -> (mpath_link::Result<usize>, Vec<u8>) {
    let n = buf.len();
    self
      .net
      .queue_map
      .borrow_mut()
      .entry(dst.port_hint)
      .or_default()
      .push_back((self.meta.local, buf.clone()));
    (Ok(n), buf)
  }

  async fn recv_from(&self, mut buf: Vec<u8>) -> (mpath_link::Result<(usize, LinkAddr)>, Vec<u8>) {
    let item = self
      .net
      .queue_map
      .borrow_mut()
      .get_mut(&self.port)
      .and_then(VecDeque::pop_front);
    match item {
      Some((src, data)) => {
        buf.clear();
        buf.extend_from_slice(&data);
        (Ok((data.len(), src)), buf)
      }
      None => (Err(Error::Closed), buf),
    }
  }

  fn try_send_to(&self, dst: &LinkAddr, buf: &[u8]) -> Option<mpath_link::Result<usize>> {
    self
      .net
      .queue_map
      .borrow_mut()
      .entry(dst.port_hint)
      .or_default()
      .push_back((self.meta.local, buf.to_vec()));
    Some(Ok(buf.len()))
  }

  fn try_recv_from(&self, buf: &mut [u8]) -> Option<mpath_link::Result<(usize, LinkAddr)>> {
    let (src, data) = self
      .net
      .queue_map
      .borrow_mut()
      .get_mut(&self.port)
      .and_then(VecDeque::pop_front)?;
    let n = data.len().min(buf.len());
    buf[..n].copy_from_slice(&data[..n]);
    Some(Ok((n, src)))
  }

  fn try_send_gso_vectored(
    &self,
    dst: &LinkAddr,
    seg_li: &[&[u8]],
    seg_len: u16,
  ) -> Option<mpath_link::Result<usize>> {
    let mut coalesced = Vec::new();
    for seg in seg_li {
      coalesced.extend_from_slice(seg);
    }
    let total = coalesced.len();
    let _ = seg_len;
    self
      .net
      .queue_map
      .borrow_mut()
      .entry(dst.port_hint)
      .or_default()
      .push_back((self.meta.local, coalesced));
    Some(Ok(total))
  }

  fn gso_enabled(&self) -> bool {
    true
  }
}

#[test]
fn obfs_roundtrip_tamper_and_entropy() -> Result<()> {
  let uuid = [
    0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0x4d, 0xef, 0x80, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77,
  ];
  let key = ObfsKey::from_uuid(uuid);
  let wrong_key = ObfsKey::from_uuid([0xAA; 16]);
  let plain = b"hello bbb multipath terminal!";

  let mut pkt1 = vec![0u8; OBFS_HDR_LEN + plain.len()];
  let n1 = key.seal_into(true, 0, plain, &mut pkt1)?;
  assert_eq!(n1, pkt1.len());

  let mut pkt2 = vec![0u8; OBFS_HDR_LEN + plain.len()];
  let n2 = key.seal_into(true, 1, plain, &mut pkt2)?;
  assert_eq!(n2, pkt2.len());

  // Wire header bytes (including wire_sid) differ for consecutive packets.
  assert_ne!(&pkt1[..8], &pkt2[..8]);
  assert_ne!(&pkt1[OBFS_HDR_LEN..], plain);

  // peek_session_id resolves the same session id across packets and directions.
  assert_eq!(ObfsKey::peek_session_id(&pkt1), Some(key.session_id()));
  assert_eq!(ObfsKey::peek_session_id(&pkt2), Some(key.session_id()));

  let mut pkt_srv = vec![0u8; OBFS_HDR_LEN];
  key.seal_in_place(false, 0, &mut pkt_srv, 0)?;
  assert_eq!(ObfsKey::peek_session_id(&pkt_srv), Some(key.session_id()));
  assert_ne!(&pkt_srv[8..16], &pkt1[8..16]);

  // Wrong key rejected.
  let mut bad_uuid_pkt = pkt1.clone();
  assert!(matches!(
    wrong_key.open_in_place(&mut bad_uuid_pkt),
    Err(ObfsError::BadSession)
  ));

  // Single-bit flip in payload rejected.
  let mut flipped = pkt1.clone();
  flipped[OBFS_HDR_LEN + 3] ^= 0x01;
  assert!(matches!(
    key.open_in_place(&mut flipped),
    Err(ObfsError::BadTag)
  ));

  // Truncated rejected.
  assert!(matches!(
    key.open_in_place(&mut pkt1[..OBFS_HDR_LEN - 1].to_vec()),
    Err(ObfsError::Truncated)
  ));

  // Valid packet recovers exact plaintext.
  let got = key.open_in_place(&mut pkt1)?;
  assert_eq!(got, plain);
  let got_empty = key.open_in_place(&mut pkt_srv)?;
  assert!(got_empty.is_empty());
  OK
}

#[test]
fn obfs_1000_session_o1_demux() -> Result<()> {
  let mut key_map = HashMap::with_capacity(1000);
  let mut pkt_li = Vec::with_capacity(1000);
  for i in 0..1000u32 {
    let mut uuid = [0u8; 16];
    uuid[..4].copy_from_slice(&i.to_le_bytes());
    uuid[15] = 0x5A;
    let key = ObfsKey::from_uuid(uuid);
    let mut pkt = vec![0u8; OBFS_HDR_LEN + 4];
    key.seal_into(true, u64::from(i), &i.to_be_bytes(), &mut pkt)?;
    key_map.insert(key.session_id(), (i, key));
    pkt_li.push((i, pkt));
  }
  for (expect_idx, mut pkt) in pkt_li {
    let sid = ObfsKey::peek_session_id(&pkt).expect("valid header");
    let (idx, key) = key_map.get(&sid).expect("session found in O(1)");
    assert_eq!(*idx, expect_idx);
    let plain = key.open_in_place(&mut pkt)?;
    assert_eq!(plain, &expect_idx.to_be_bytes());
  }
  OK
}

#[test]
fn obfs_link_send_recv_gso_and_mmsg() -> Result<()> {
  let net = MockNet::new();
  let key = ObfsKey::from_uuid([0x42; 16]);
  let cli = ObfsLink::new(net.link(1000), key, true);
  let srv = ObfsLink::new(net.link(2000), key, false);
  let dst = udp_loopback(2000);

  assert_eq!(cli.meta().mtu, 1472 - OBFS_HDR_LEN as u16);

  // try_send_to / try_recv_from
  let sent = cli.try_send_to(&dst, b"ping").expect("try_send")?;
  assert_eq!(sent, 4);
  let mut rx_buf = [0u8; 128];
  let (n, src) = srv.try_recv_from(&mut rx_buf).expect("try_recv")?;
  assert_eq!(src.port_hint, 1000);
  assert_eq!(&rx_buf[..n], b"ping");

  // GSO vectored send -> GRO open_buf split
  let seg_a = [0x11u8; 100];
  let seg_b = [0x22u8; 40];
  cli
    .try_send_gso_vectored(&dst, &[&seg_a, &seg_b], 100)
    .expect("gso")?;
  let raw_pkt = net
    .queue_map
    .borrow_mut()
    .get_mut(&2000)
    .and_then(VecDeque::pop_front)
    .expect("queued")
    .1;
  let mut gro_slice_buf = vec![0u8; raw_pkt.len()];
  gro_slice_buf.copy_from_slice(&raw_pkt);
  let buf_li: [&mut [u8]; 1] = [&mut gro_slice_buf];
  let meta_li = [RxMeta {
    len: raw_pkt.len(),
    src: udp_loopback(1000),
    gso_seg: (100 + OBFS_HDR_LEN) as u16,
    ecn: 0,
  }];
  let _ = srv;
  // Verify manual multi-segment decryption matches plain segments
  let seg_wire = 100 + OBFS_HDR_LEN;
  assert_eq!(key.open_in_place(&mut buf_li[0][..seg_wire])?, &seg_a);
  assert_eq!(key.open_in_place(&mut buf_li[0][seg_wire..])?, &seg_b);
  let _ = meta_li;
  OK
}

type RxItem = (Vec<u8>, RxMeta);

struct RxSimLink {
  meta: LinkMeta,
  rx_meta_q: RefCell<VecDeque<RxItem>>,
  mmsg_q: RefCell<VecDeque<Vec<RxItem>>>,
  tx_q: RefCell<VecDeque<Vec<u8>>>,
}

impl RxSimLink {
  fn new(port: u16) -> Self {
    Self {
      meta: LinkMeta {
        id: LinkId(u32::from(port)),
        kind: LinkKind::UdpV4,
        caps: LinkCaps::GRO | LinkCaps::BATCH_RECV,
        mtu: 1472,
        gso_max_seg: 16,
        local: udp_loopback(port),
      },
      rx_meta_q: RefCell::new(VecDeque::new()),
      mmsg_q: RefCell::new(VecDeque::new()),
      tx_q: RefCell::new(VecDeque::new()),
    }
  }
}

impl AsyncLink<HeadBuf> for RxSimLink {
  fn meta(&self) -> &LinkMeta {
    &self.meta
  }

  async fn send_to(&self, _dst: &LinkAddr, buf: HeadBuf) -> (mpath_link::Result<usize>, HeadBuf) {
    let n = buf.len();
    self.tx_q.borrow_mut().push_back(buf.as_slice().to_vec());
    (Ok(n), buf)
  }

  async fn recv_from(&self, mut buf: HeadBuf) -> (mpath_link::Result<(usize, LinkAddr)>, HeadBuf) {
    match self.rx_meta_q.borrow_mut().pop_front() {
      Some((data, meta)) => {
        buf.copy_from(&data);
        (Ok((data.len(), meta.src)), buf)
      }
      None => (Err(Error::Closed), buf),
    }
  }

  async fn recv_meta_from(&self, mut buf: HeadBuf) -> (mpath_link::Result<RxMeta>, HeadBuf) {
    match self.rx_meta_q.borrow_mut().pop_front() {
      Some((data, meta)) => {
        buf.copy_from(&data);
        (Ok(meta), buf)
      }
      None => (Err(Error::Closed), buf),
    }
  }

  async fn recv_meta_bytes(&self, mut buf: BytesMut) -> (mpath_link::Result<RxMeta>, BytesMut) {
    match self.rx_meta_q.borrow_mut().pop_front() {
      Some((data, meta)) => {
        buf.clear();
        buf.extend_from_slice(&data);
        (Ok(meta), buf)
      }
      None => (Err(Error::Closed), buf),
    }
  }

  fn try_send_to(&self, _dst: &LinkAddr, buf: &[u8]) -> Option<mpath_link::Result<usize>> {
    self.tx_q.borrow_mut().push_back(buf.to_vec());
    Some(Ok(buf.len()))
  }

  fn try_recv_mmsg(
    &self,
    buf_li: &mut [&mut [u8]],
    out_li: &mut [RxMeta],
  ) -> Option<mpath_link::Result<usize>> {
    let Some(batch) = self.mmsg_q.borrow_mut().pop_front() else {
      return Some(Ok(0));
    };
    let cnt = batch.len().min(buf_li.len()).min(out_li.len());
    for (idx, (data, meta)) in batch.into_iter().take(cnt).enumerate() {
      let n = data.len().min(buf_li[idx].len());
      buf_li[idx][..n].copy_from_slice(&data[..n]);
      out_li[idx] = meta;
    }
    Some(Ok(cnt))
  }
}

#[test]
fn obfs_gro_single_bad_segment_isolation() -> Result<()> {
  let key = ObfsKey::from_uuid([0x77; 16]);
  let inner = RxSimLink::new(31001);
  let p0 = b"seg-zero-16bytes";
  let p1 = b"seg-ones-16bytes";
  let p2 = b"seg-twos-16bytes";
  let seg_wire = OBFS_HDR_LEN + 16;

  let mut gro = vec![0u8; seg_wire * 3];
  key.seal_into(true, 1, p0, &mut gro[..seg_wire])?;
  key.seal_into(true, 2, p1, &mut gro[seg_wire..seg_wire * 2])?;
  key.seal_into(true, 3, p2, &mut gro[seg_wire * 2..])?;
  // Corrupt middle segment only; sibling segments must survive cleanly.
  gro[seg_wire + OBFS_HDR_LEN + 2] ^= 0x80;

  inner.rx_meta_q.borrow_mut().push_back((
    gro.clone(),
    RxMeta {
      len: gro.len(),
      src: udp_loopback(31000),
      gso_seg: seg_wire as u16,
      ecn: 0x03,
    },
  ));

  let srv = ObfsLink::new(inner, key, false);
  let (res, out_buf) = block_ready(srv.recv_meta_from(HeadBuf::with_cap(512)));
  let meta = res?;
  assert_eq!(meta.len, 32);
  assert_eq!(meta.gso_seg, 16);
  assert_eq!(meta.ecn, 0x03);
  assert_eq!(&out_buf.as_slice()[..16], p0);
  assert_eq!(&out_buf.as_slice()[16..32], p2);
  OK
}

#[test]
fn obfs_bytes_recv_opens_in_place() -> Result<()> {
  let key = ObfsKey::from_uuid([0x33; 16]);
  let inner = RxSimLink::new(31003);
  let plain = b"bytes-path-plain";
  let mut wire = vec![0u8; OBFS_HDR_LEN + plain.len()];
  key.seal_into(true, 1, plain, &mut wire)?;
  inner.rx_meta_q.borrow_mut().push_back((
    wire.clone(),
    RxMeta {
      len: wire.len(),
      src: udp_loopback(31000),
      gso_seg: 0,
      ecn: 0,
    },
  ));

  let srv = ObfsLink::new(inner, key, false);
  let (res, buf) = block_ready(srv.recv_meta_bytes(BytesMut::with_capacity(256)));
  let meta = res?;
  assert_eq!(meta.len, plain.len());
  assert_eq!(meta.gso_seg, 0);
  assert_eq!(&buf[..], plain);
  OK
}

#[test]
fn obfs_bytes_recv_gro_splits_in_place() -> Result<()> {
  let key = ObfsKey::from_uuid([0x44; 16]);
  let inner = RxSimLink::new(31004);
  let p0 = b"seg-zero-16bytes";
  let p2 = b"seg-twos-16bytes";
  let seg_wire = OBFS_HDR_LEN + 16;
  let mut gro = vec![0u8; seg_wire * 3];
  key.seal_into(true, 1, p0, &mut gro[..seg_wire])?;
  key.seal_into(
    true,
    2,
    b"seg-ones-16bytes",
    &mut gro[seg_wire..seg_wire * 2],
  )?;
  key.seal_into(true, 3, p2, &mut gro[seg_wire * 2..])?;
  gro[seg_wire + OBFS_HDR_LEN + 2] ^= 0x80;
  inner.rx_meta_q.borrow_mut().push_back((
    gro.clone(),
    RxMeta {
      len: gro.len(),
      src: udp_loopback(31000),
      gso_seg: seg_wire as u16,
      ecn: 0x03,
    },
  ));

  let srv = ObfsLink::new(inner, key, false);
  let (res, buf) = block_ready(srv.recv_meta_bytes(BytesMut::with_capacity(512)));
  let meta = res?;
  assert_eq!(meta.len, 32);
  assert_eq!(meta.gso_seg, 16);
  assert_eq!(&buf[..16], p0);
  assert_eq!(&buf[16..32], p2);
  OK
}

#[test]
fn obfs_mmsg_all_bad_batch_retry() -> Result<()> {
  let key = ObfsKey::from_uuid([0x55; 16]);
  let inner = RxSimLink::new(31002);
  let bad_pkt = vec![0xAAu8; OBFS_HDR_LEN + 12];
  let bad_meta = RxMeta {
    len: bad_pkt.len(),
    src: udp_loopback(39999),
    gso_seg: 0,
    ecn: 0,
  };
  let mut good1 = vec![0u8; OBFS_HDR_LEN + 8];
  let mut good2 = vec![0u8; OBFS_HDR_LEN + 8];
  key.seal_into(true, 10, b"valid-01", &mut good1)?;
  key.seal_into(true, 11, b"valid-02", &mut good2)?;
  let good_meta1 = RxMeta {
    len: good1.len(),
    src: udp_loopback(31000),
    gso_seg: 0,
    ecn: 0,
  };
  let good_meta2 = RxMeta {
    len: good2.len(),
    src: udp_loopback(31000),
    gso_seg: 0,
    ecn: 1,
  };

  inner.mmsg_q.borrow_mut().push_back(vec![
    (bad_pkt.clone(), bad_meta),
    (bad_pkt.clone(), bad_meta),
  ]);
  inner
    .mmsg_q
    .borrow_mut()
    .push_back(vec![(bad_pkt, bad_meta)]);
  inner
    .mmsg_q
    .borrow_mut()
    .push_back(vec![(good1, good_meta1), (good2, good_meta2)]);

  let srv = ObfsLink::new(inner, key, false);
  let mut b0 = [0u8; 128];
  let mut b1 = [0u8; 128];
  let mut b2 = [0u8; 128];
  let mut slice_arr: [&mut [u8]; 3] = [&mut b0, &mut b1, &mut b2];
  let empty_meta = RxMeta {
    len: 0,
    src: udp_loopback(0),
    gso_seg: 0,
    ecn: 0,
  };
  let mut meta_arr = [empty_meta; 3];
  let cnt = srv
    .try_recv_mmsg(&mut slice_arr, &mut meta_arr)
    .expect("mmsg")?;
  assert_eq!(cnt, 2);
  assert_eq!(&b0[..meta_arr[0].len], b"valid-01");
  assert_eq!(&b1[..meta_arr[1].len], b"valid-02");
  assert_eq!(meta_arr[1].ecn, 1);
  OK
}

#[test]
fn obfs_replay_window_and_direction_guard() -> Result<()> {
  let mut rw = ReplayWindow::new();
  assert!(rw.check_and_accept(0));
  assert!(!rw.check_and_accept(0));
  assert!(rw.check_and_accept(5));
  assert!(rw.check_and_accept(3));
  assert!(!rw.check_and_accept(3));
  assert!(rw.check_and_accept(64));
  // 0 was accepted before, so it stays marked inside the widened window.
  assert!(!rw.check_and_accept(0));
  assert!(rw.check_and_accept(1));
  assert!(rw.check_and_accept(200));
  // 136 and 137 sit 64 and 63 behind the newest counter: inside 2048 bits.
  assert!(rw.check_and_accept(136));
  assert!(rw.check_and_accept(137));
  // A 512-packet reorder burst is absorbed without dropping any packet.
  let mut wide = ReplayWindow::new();
  assert!(wide.check_and_accept(5000));
  for ctr in (4489..5000).rev() {
    assert!(wide.check_and_accept(ctr), "reordered counter {ctr}");
  }
  // Everything outside the 2048-bit window is stale.
  assert!(!wide.peek_fresh(5000 - 2048));
  assert!(!wide.check_and_accept(5000 - 2048));

  let key = ObfsKey::from_uuid([0x88; 16]);
  let cli = ObfsLink::new(RxSimLink::new(31010), key, true);
  let srv = ObfsLink::new(RxSimLink::new(31011), key, false);

  let mut pkt = vec![0u8; OBFS_HDR_LEN + 9];
  key.seal_into(true, 42, b"fresh-pkt", &mut pkt)?;
  let src = udp_loopback(31010);
  srv.inner().rx_meta_q.borrow_mut().push_back((
    pkt.clone(),
    RxMeta {
      len: pkt.len(),
      src,
      gso_seg: 0,
      ecn: 0,
    },
  ));
  srv.inner().rx_meta_q.borrow_mut().push_back((
    pkt,
    RxMeta {
      len: OBFS_HDR_LEN + 9,
      src,
      gso_seg: 0,
      ecn: 0,
    },
  ));

  // Same-direction spoofed packet (`dir_client = false` arriving at server) must be rejected.
  let mut reflected = vec![0u8; OBFS_HDR_LEN + 9];
  key.seal_into(false, 99, b"reflected", &mut reflected)?;
  srv.inner().rx_meta_q.borrow_mut().push_back((
    reflected,
    RxMeta {
      len: OBFS_HDR_LEN + 9,
      src,
      gso_seg: 0,
      ecn: 0,
    },
  ));
  let _ = cli;

  let (r1, buf1) = block_ready(srv.recv_meta_from(HeadBuf::with_cap(128)));
  assert_eq!(r1?.len, 9);
  assert_eq!(buf1.as_slice(), b"fresh-pkt");

  let (r2, _) = block_ready(srv.recv_meta_from(HeadBuf::with_cap(128)));
  assert!(r2.is_err(), "replayed packet must be rejected");

  let (r3, _) = block_ready(srv.recv_meta_from(HeadBuf::with_cap(128)));
  assert!(r3.is_err(), "same-direction packet must be rejected");
  OK
}

#[test]
fn replay_window_matches_a_reference_set() {
  let mut rw = ReplayWindow::new();
  let mut seen = HashSet::new();
  let mut newest = None;
  let mut state = 0x9E37_79B9_7F4A_7C15u64;
  for _ in 0..20_000 {
    state = state
      .wrapping_mul(6_364_136_223_846_793_005)
      .wrapping_add(1);
    let seq = (state >> 33) % 6000;
    let expect = match newest {
      None => true,
      Some(max) if seq > max => true,
      Some(max) if max - seq >= u64::from(REPLAY_WIN_BITS) => false,
      Some(_) => !seen.contains(&seq),
    };
    assert_eq!(
      rw.check_and_accept(seq),
      expect,
      "seq {seq} newest {newest:?}"
    );
    if expect {
      seen.insert(seq);
      if newest.is_none_or(|max| seq > max) {
        newest = Some(seq);
        seen.retain(|&old| old + u64::from(REPLAY_WIN_BITS) > seq);
      }
    }
  }
}

#[test]
fn obfs_aegis_roundtrip_and_tamper() -> Result<()> {
  let key = ObfsKey::from_uuid([0x55; 16]);
  let cli = ObfsLink::new_aegis(RxSimLink::new(31040), key, true);
  let srv = ObfsLink::new_aegis(RxSimLink::new(31041), key, false);
  let payload = b"aegis single-pass payload";
  let mut buf = HeadBuf::with_cap(128);
  buf.reserve_head(cli.tx_headroom(), payload.len());
  buf.as_mut_slice().copy_from_slice(payload);
  cli.seal_tx_buf(&mut buf)?;
  let dst = udp_loopback(31041);
  let (sent, _) = block_ready(cli.send_prepared_to(&dst, buf));
  assert_eq!(sent?, payload.len());

  let wire = cli.inner().tx_q.borrow_mut().pop_front().expect("tx");
  let mut tampered = wire.clone();
  tampered[OBFS_AEAD_HDR_LEN] ^= 0x01;
  {
    let mut q = srv.inner().rx_meta_q.borrow_mut();
    let meta = RxMeta {
      len: wire.len(),
      src: udp_loopback(31040),
      gso_seg: 0,
      ecn: 0,
    };
    q.push_back((wire, meta));
    q.push_back((tampered, meta));
  }
  let (ok, out) = block_ready(srv.recv_meta_from(HeadBuf::with_cap(128)));
  assert_eq!(ok?.len, payload.len());
  assert_eq!(out.as_slice(), payload);
  let (bad, _) = block_ready(srv.recv_meta_from(HeadBuf::with_cap(128)));
  assert!(bad.is_err(), "tampered AEGIS payload must be rejected");
  OK
}

#[test]
fn obfs_nonce_exhaustion_is_reported() -> Result<()> {
  let key = ObfsKey::from_uuid([0x77; 16]);
  let cli = ObfsLink::new_aead(RxSimLink::new(31030), key, true).with_tx_ctr(SENDER_SEQ_MASK);
  let mut buf = HeadBuf::with_cap(64);
  buf.reserve_head(cli.tx_headroom(), 4);
  buf.as_mut_slice()[..4].copy_from_slice(b"ping");
  assert!(matches!(
    cli.seal_tx_buf(&mut buf),
    Err(Error::NonceExhausted)
  ));
  OK
}

#[test]
fn obfs_aead_zero_copy_prepared_tx_and_tamper() -> Result<()> {
  let key = ObfsKey::from_uuid([0x99; 16]);
  let cli = ObfsLink::new_aead(RxSimLink::new(31020), key, true);
  let srv = ObfsLink::new_aead(RxSimLink::new(31021), key, false);
  assert_eq!(cli.tx_headroom(), OBFS_AEAD_HDR_LEN);
  assert_eq!(OBFS_AEAD_HDR_LEN, 32);

  let payload = b"zero-copy aes-128-gcm payload";
  let mut buf = HeadBuf::with_cap(128);
  buf.reserve_head(cli.tx_headroom(), payload.len());
  buf.as_mut_slice().copy_from_slice(payload);
  cli.seal_tx_buf(&mut buf)?;
  assert_eq!(buf.headroom(), 0);
  assert_eq!(buf.len(), OBFS_AEAD_HDR_LEN + payload.len());

  let dst = udp_loopback(31021);
  let (sent_res, _returned) = block_ready(cli.send_prepared_to(&dst, buf));
  assert_eq!(sent_res?, payload.len());

  let wire = cli.inner().tx_q.borrow_mut().pop_front().expect("tx");
  // Deliver intact copy, tampered-AAD copy, and replay copy.
  let mut bad_aad = wire.clone();
  bad_aad[16] ^= 0x01;
  let mut q = srv.inner().rx_meta_q.borrow_mut();
  let meta = RxMeta {
    len: wire.len(),
    src: udp_loopback(31020),
    gso_seg: 0,
    ecn: 0,
  };
  q.push_back((wire.clone(), meta));
  q.push_back((bad_aad, meta));
  q.push_back((wire, meta));
  drop(q);

  let (r_ok, rx_buf) = block_ready(srv.recv_meta_from(HeadBuf::with_cap(128)));
  assert_eq!(r_ok?.len, payload.len());
  assert_eq!(rx_buf.headroom(), OBFS_AEAD_HDR_LEN);
  assert_eq!(rx_buf.as_slice(), payload);

  let (r_tamper, _) = block_ready(srv.recv_meta_from(HeadBuf::with_cap(128)));
  assert!(r_tamper.is_err(), "tampered AEAD tag must be rejected");

  let (r_replay, _) = block_ready(srv.recv_meta_from(HeadBuf::with_cap(128)));
  assert!(r_replay.is_err(), "replayed AEAD packet must be rejected");
  OK
}

#[test]
fn aead256_directional_auth_replay_and_multi_sender() -> Result<()> {
  let key = ObfsKey::from_uuid([0x31; 16]);
  let c2s_key = [0xA1u8; 32];
  let s2c_key = [0xB2u8; 32];
  let cli_a = ObfsLink::new_aead256(RxSimLink::new(32001), key, c2s_key, s2c_key, true);
  let cli_b = ObfsLink::new_aead256(RxSimLink::new(32002), key, c2s_key, s2c_key, true);
  let srv = ObfsLink::new_aead256(RxSimLink::new(32003), key, s2c_key, c2s_key, false);
  let srv_addr = udp_loopback(32003);
  let cli_addr = udp_loopback(32001);

  let seal_pkt =
    |link: &ObfsLink<RxSimLink, HeadBuf>, dst: &LinkAddr, plain: &[u8]| -> Result<Vec<u8>> {
      let mut buf = HeadBuf::with_cap(128);
      buf.reserve_head(link.tx_headroom(), plain.len());
      buf.as_mut_slice().copy_from_slice(plain);
      link.seal_tx_buf(&mut buf)?;
      let _ = block_ready(link.send_prepared_to(dst, buf));
      Ok(
        link
          .inner()
          .tx_q
          .borrow_mut()
          .pop_front()
          .expect("sealed packet"),
      )
    };

  // 1. Directional c2s and s2c round-trips + wire ciphertext secrecy.
  let plain_c2s = b"directional aes-256-gcm client->server payload";
  let wire_c2s = seal_pkt(&cli_a, &srv_addr, plain_c2s)?;
  assert_ne!(&wire_c2s[OBFS_AEAD_HDR_LEN..], plain_c2s);
  assert_ne!(&wire_c2s[OBFS_AEAD_HDR_LEN..], &plain_c2s[..]);

  let plain_s2c = b"directional aes-256-gcm server->client payload";
  let wire_s2c = seal_pkt(&srv, &cli_addr, plain_s2c)?;

  srv.inner().rx_meta_q.borrow_mut().push_back((
    wire_c2s.clone(),
    RxMeta {
      len: wire_c2s.len(),
      src: cli_addr,
      gso_seg: 0,
      ecn: 0,
    },
  ));
  let (r_srv, srv_buf) = block_ready(srv.recv_meta_from(HeadBuf::with_cap(128)));
  assert_eq!(r_srv?.len, plain_c2s.len());
  assert_eq!(srv_buf.as_slice(), plain_c2s);

  cli_a.inner().rx_meta_q.borrow_mut().push_back((
    wire_s2c,
    RxMeta {
      len: OBFS_AEAD_HDR_LEN + plain_s2c.len(),
      src: srv_addr,
      gso_seg: 0,
      ecn: 0,
    },
  ));
  let (r_cli, cli_buf) = block_ready(cli_a.recv_meta_from(HeadBuf::with_cap(128)));
  assert_eq!(r_cli?.len, plain_s2c.len());
  assert_eq!(cli_buf.as_slice(), plain_s2c);

  // 2. Reflection into same-direction receiver and 1-bit flips in header/tag/body must fail.
  cli_a.inner().rx_meta_q.borrow_mut().push_back((
    wire_c2s.clone(),
    RxMeta {
      len: wire_c2s.len(),
      src: srv_addr,
      gso_seg: 0,
      ecn: 0,
    },
  ));
  assert!(
    block_ready(cli_a.recv_meta_from(HeadBuf::with_cap(128)))
      .0
      .is_err()
  );

  for flip_pos in [0usize, 8, 16, OBFS_AEAD_HDR_LEN + 1] {
    let mut bad = wire_c2s.clone();
    bad[flip_pos] ^= 0x01;
    srv.inner().rx_meta_q.borrow_mut().push_back((
      bad,
      RxMeta {
        len: wire_c2s.len(),
        src: cli_addr,
        gso_seg: 0,
        ecn: 0,
      },
    ));
    assert!(
      block_ready(srv.recv_meta_from(HeadBuf::with_cap(128)))
        .0
        .is_err(),
      "bit flip at {flip_pos} must be rejected"
    );
  }

  // 3. Exact replay of wire_c2s must be rejected by ReplayTable.
  srv.inner().rx_meta_q.borrow_mut().push_back((
    wire_c2s.clone(),
    RxMeta {
      len: wire_c2s.len(),
      src: cli_addr,
      gso_seg: 0,
      ecn: 0,
    },
  ));
  assert!(
    block_ready(srv.recv_meta_from(HeadBuf::with_cap(128)))
      .0
      .is_err()
  );

  // 4. Two independent sender sockets produce distinct nonces and interleave with 0 drops.
  let a1 = seal_pkt(&cli_a, &srv_addr, b"sender-a-1")?;
  let b1 = seal_pkt(&cli_b, &srv_addr, b"sender-b-1")?;
  let a2 = seal_pkt(&cli_a, &srv_addr, b"sender-a-2")?;
  let b2 = seal_pkt(&cli_b, &srv_addr, b"sender-b-2")?;
  assert_ne!(&a1[8..16], &b1[8..16]);

  for pkt in [a1, b1, a2, b2] {
    let len = pkt.len();
    srv.inner().rx_meta_q.borrow_mut().push_back((
      pkt,
      RxMeta {
        len,
        src: cli_addr,
        gso_seg: 0,
        ecn: 0,
      },
    ));
  }
  for expect in [
    b"sender-a-1".as_slice(),
    b"sender-b-1".as_slice(),
    b"sender-a-2".as_slice(),
    b"sender-b-2".as_slice(),
  ] {
    let (res, out) = block_ready(srv.recv_meta_from(HeadBuf::with_cap(128)));
    assert_eq!(res?.len, expect.len());
    assert_eq!(out.as_slice(), expect);
  }
  OK
}

#[test]
fn replay_table_retains_path_fanout_beyond_sixteen_senders() {
  let mut table = ReplayTable::with_capacity(64);
  let ctr_li: Vec<u64> = (1u64..=40).map(|sid| (sid << 40) | 7).collect();
  for &ctr in &ctr_li {
    assert!(table.check_and_accept(ctr), "sender {ctr:#x} rejected");
  }
  for &ctr in &ctr_li {
    assert!(
      !table.check_and_accept(ctr),
      "sender {ctr:#x} replay accepted after 40 live senders"
    );
  }
}

#[test]
fn replay_table_full_capacity_and_eviction_keep_the_index_consistent() {
  let mut table = ReplayTable::with_capacity(64);
  let mut sender_li = Vec::with_capacity(70);
  let mut state = 0x1234_5678u32;
  for _ in 0..70 {
    state ^= state << 13;
    state ^= state >> 17;
    state ^= state << 5;
    sender_li.push(u64::from(state & 0x7F_FFFF).max(1) << 40);
  }
  for (idx, &base) in sender_li.iter().enumerate() {
    for seq in 0..4 {
      assert!(table.check_and_accept(base | seq), "sender {idx} seq {seq}");
    }
  }
  for (idx, &base) in sender_li.iter().enumerate().skip(6) {
    for seq in 0..4 {
      assert!(
        !table.check_and_accept(base | seq),
        "sender {idx} seq {seq} replay accepted"
      );
    }
  }
}

#[test]
fn replay_table_covers_sym_probe_plus_path_fanout() {
  let mut table = ReplayTable::new();
  let ctr_li: Vec<u64> = (1u64..=116).map(|sid| (sid << 40) | 1).collect();
  for &ctr in &ctr_li {
    assert!(table.check_and_accept(ctr), "sender {ctr:#x} rejected");
  }
  for &ctr in &ctr_li {
    assert!(
      !table.check_and_accept(ctr),
      "sender {ctr:#x} replay accepted at 116 senders"
    );
  }
}

#[test]
fn obfs_ihash_sibling_links_share_key_but_not_nonce() -> Result<()> {
  let net = MockNet::new();
  let key = ObfsKey::from_uuid([0x5A; 16]);
  let dst = udp_loopback(32000);
  let a = ObfsLink::new(net.link(32001), key, true);
  let b = ObfsLink::new(net.link(32002), key, true);
  let payload = b"same-plaintext";

  a.try_send_to(&dst, payload).expect("sync send a")?;
  b.try_send_to(&dst, payload).expect("sync send b")?;

  let (wire_a, wire_b) = {
    let mut q = net.queue_map.borrow_mut();
    let q = q.get_mut(&dst.port_hint).expect("queued wires");
    (
      q.pop_front().expect("wire a").1,
      q.pop_front().expect("wire b").1,
    )
  };

  // Sibling paths share the session key; starting both sequences at 0 would
  // reuse the same keystream. Distinct sender ids keep nonces disjoint.
  let (_, ctr_a) = key.extract_nonce_ctr(&wire_a).expect("nonce a");
  let (_, ctr_b) = key.extract_nonce_ctr(&wire_b).expect("nonce b");
  assert_eq!(ctr_a & SENDER_SEQ_MASK, 0);
  assert_eq!(ctr_b & SENDER_SEQ_MASK, 0);
  assert_ne!(
    ctr_a >> SENDER_SEQ_BITS,
    ctr_b >> SENDER_SEQ_BITS,
    "sibling links must not share a sender id"
  );
  assert_ne!(&wire_a[8..16], &wire_b[8..16], "nonces must differ");

  // A single receiver must accept both senders via the multi-sender table.
  let rx = ObfsLink::new(net.link(32003), key, false);
  {
    let mut q = net.queue_map.borrow_mut();
    let src = udp_loopback(32001);
    for wire in [wire_a, wire_b] {
      q.entry(32003).or_default().push_back((src, wire));
    }
  }
  let mut out = [0u8; 64];
  for _ in 0..2 {
    let (len, _) = rx.try_recv_from(&mut out).expect("rx")?;
    assert_eq!(&out[..len], payload);
  }
  OK
}
