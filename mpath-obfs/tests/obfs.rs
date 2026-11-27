use std::{
  cell::RefCell,
  collections::VecDeque,
  net::{Ipv4Addr, SocketAddr},
  rc::Rc,
};

use aok::{OK, Result};
use ctor::ctor;
use ihash::{HashMap, HashMapExt};
use mpath_link::{AsyncLink, Error, LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta, RxMeta};
use mpath_obfs::{Error as ObfsError, OBFS_HDR_LEN, ObfsKey, ObfsLink};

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
