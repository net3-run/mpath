//! Real 4-port loopback UDP (`mpath_link_udp::MultiUdpPool`) bulk transfer via `MpSession`.

use std::{
  io::ErrorKind,
  net::SocketAddr,
  sync::mpsc,
  thread,
  time::{Duration, Instant},
};

use aok::{OK, Void};
use bytes::Bytes;
use ihash::hash64;
use mpath_cc::CongestionMode;
use mpath_codec::{Reader, Writer};
use mpath_core::{
  MpConfig, MpSession, Role, StreamClass,
  wire::{CAP_MTU_PROBE, CAP_MULTI_PATH, CloseReason, Frame, Header, HelloAck, PacketKind},
};
use mpath_link::{DatagramLink, Error as LinkError, LinkAddr, LinkId, LinkKind};
use mpath_link_udp::{UdpConfig, UdpLink};

const PORT_CNT: usize = 4;
const BLOCK_LEN: usize = 128 * 1024;
const BLOCK_CNT: usize = 32; // 4 MiB
const IO_TIMEOUT: Duration = Duration::from_secs(20);

struct UdpHarness {
  session: MpSession,
  link_li: Vec<UdpLink>,
  bind_li: Vec<(usize, LinkAddr)>,
  scratch: Vec<u8>,
}

impl UdpHarness {
  fn new(session: MpSession, link_li: Vec<UdpLink>) -> Self {
    let mut bind_li = Vec::with_capacity(session.path_cnt());
    for id in 0..session.path_cnt() {
      if let Some((link_idx, remote)) = session.path_bind(id) {
        bind_li.push((usize::from(link_idx), remote));
      }
    }
    Self {
      session,
      link_li,
      bind_li,
      scratch: vec![0u8; 4096],
    }
  }

  fn route_or_add(&mut self, link_idx: usize, src: LinkAddr, now: Instant) -> Option<usize> {
    if let Some(id) = self
      .bind_li
      .iter()
      .position(|&(idx, r)| idx == link_idx && r == src)
    {
      return Some(id);
    }
    let can_add = self.session.path_li_len() < self.session.path_max()
      && (self.session.role() == Role::Server || self.session.is_known_peer(src));
    if !can_add {
      return None;
    }
    let idx16 = u16::try_from(link_idx).ok()?;
    let caps = self.link_li[link_idx].meta().caps;
    let id = self
      .session
      .add_path_with_caps(idx16, src, caps, now)
      .ok()?;
    if id == self.bind_li.len() {
      self.bind_li.push((link_idx, src));
    }
    Some(id)
  }

  fn expand(&mut self, now: Instant) {
    let Some(&(_, base)) = self.bind_li.first() else {
      return;
    };
    let pair_li = self
      .session
      .plan_peer_port_expansion(base, self.link_li.len());
    for (link_idx, remote) in pair_li {
      if self
        .bind_li
        .iter()
        .any(|&(idx, r)| idx == link_idx && r == remote)
      {
        continue;
      }
      if let Ok(idx16) = u16::try_from(link_idx)
        && let Ok(caps) = self.link_li.get(link_idx).map(|l| l.meta().caps).ok_or(())
        && let Ok(id) = self.session.add_path_with_caps(idx16, remote, caps, now)
        && id == self.bind_li.len()
      {
        self.bind_li.push((link_idx, remote));
      }
    }
  }

  fn drive_once(&mut self) -> aok::Result<()> {
    let now = Instant::now();
    for link_idx in 0..self.link_li.len() {
      while let Some((n, src, _)) = self.link_li[link_idx].try_recv(&mut self.scratch)? {
        if let Some(path_id) = self.route_or_add(link_idx, src, now) {
          let _ = self.session.on_datagram(path_id, &self.scratch[..n], now);
        }
      }
    }
    self.expand(now);
    let Self {
      session,
      link_li,
      bind_li,
      ..
    } = self;
    session.poll_transmit(now, &mut |path_id, buf| {
      let Some(&(link_idx, remote)) = bind_li.get(path_id) else {
        return 0;
      };
      match link_li[link_idx].try_send(&remote, buf) {
        Ok(sent) => sent,
        Err(LinkError::Io(ref err)) if err.kind() == ErrorKind::WouldBlock => 0,
        Err(_) => buf.len(),
      }
    });
    thread::sleep(Duration::from_millis(1));
    Ok(())
  }
}

fn bind_udp_li(base_id: u32, port_cnt: usize) -> aok::Result<Vec<UdpLink>> {
  let cfg = UdpConfig {
    port_cnt: 1,
    port_base: 0,
    enable_gso: false,
    ..Default::default()
  };
  let mut li = Vec::with_capacity(port_cnt);
  for i in 0..port_cnt {
    let link = UdpLink::bind(&cfg, LinkId(base_id + i as u32), LinkKind::UdpV4)?;
    assert_eq!(link.pool().port_cnt(), 1);
    li.push(link);
  }
  Ok(li)
}

fn loopback_addrs(link_li: &[UdpLink]) -> aok::Result<Vec<LinkAddr>> {
  let mut addr_li = Vec::with_capacity(link_li.len());
  for link in link_li {
    let sa = link.meta().local.to_socket_addr()?;
    let lo = SocketAddr::from(([127, 0, 0, 1], sa.port()));
    addr_li.push(LinkAddr::from_socket_addr(lo));
  }
  Ok(addr_li)
}

fn local_ports(link_li: &[UdpLink]) -> Vec<u16> {
  link_li
    .iter()
    .filter_map(|l| l.meta().local.to_socket_addr().ok().map(|sa| sa.port()))
    .collect()
}

fn make_payload(total: usize) -> Vec<u8> {
  let mut buf = Vec::with_capacity(total);
  let mut x = 0x9E37_79B9_7F4A_7C15u64;
  while buf.len() < total {
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    let bytes = x.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes();
    let take = bytes.len().min(total - buf.len());
    buf.extend_from_slice(&bytes[..take]);
  }
  buf
}

fn run_loopback_transfer(cli_ports: usize, srv_ports: usize, block_cnt: usize) -> Void {
  let srv_links = bind_udp_li(100, srv_ports)?;
  let cli_links = bind_udp_li(200, cli_ports)?;
  let srv_addrs = loopback_addrs(&srv_links)?;
  let total_byte = BLOCK_LEN * block_cnt;
  let expected = make_payload(total_byte);
  let expected_digest = hash64(&expected);

  let (tx_done, rx_done) = mpsc::channel();
  let srv_thread = thread::spawn(move || -> aok::Result<(Vec<u8>, bool, Vec<u64>)> {
    let now = Instant::now();
    let srv_sess = MpSession::new(
      Role::Server,
      MpConfig::default(),
      local_ports(&srv_links),
      now,
    )?;
    let mut srv = UdpHarness::new(srv_sess, srv_links);
    let deadline = Instant::now() + IO_TIMEOUT;
    while !srv.session.is_active() {
      assert!(Instant::now() < deadline, "server handshake timed out");
      srv.drive_once()?;
    }
    let mut recv_buf = Vec::with_capacity(total_byte);
    let mut fin = false;
    while !fin && Instant::now() < deadline {
      srv.drive_once()?;
      while let Some(chunk) = srv.session.poll_chunk() {
        recv_buf.extend_from_slice(&chunk.data);
        if chunk.fin {
          fin = true;
        }
      }
    }
    let recv_pkt_li: Vec<u64> = (0..srv.session.path_cnt())
      .map(|id| srv.session.path_recv_pkt(id))
      .collect();
    let _ = tx_done.send(());
    Ok((recv_buf, fin, recv_pkt_li))
  });

  let now = Instant::now();
  let mut cli_sess = MpSession::new(
    Role::Client,
    MpConfig::default(),
    local_ports(&cli_links),
    now,
  )?;
  for addr in &srv_addrs {
    cli_sess.register_peer_addr(*addr);
  }
  let pair_cnt = cli_links.len().max(srv_addrs.len());
  for (idx, &addr) in (0..cli_links.len())
    .cycle()
    .zip(srv_addrs.iter().cycle())
    .take(pair_cnt)
  {
    cli_sess.add_path_with_caps(idx as u16, addr, cli_links[idx].meta().caps, now)?;
  }
  let mut cli = UdpHarness::new(cli_sess, cli_links);

  let deadline = Instant::now() + IO_TIMEOUT;
  while !cli.session.is_active() {
    assert!(Instant::now() < deadline, "client handshake timed out");
    cli.drive_once()?;
  }

  let stream = cli.session.open_stream(StreamClass::Highspeed, true);
  for chunk in expected.chunks(BLOCK_LEN) {
    let bytes = Bytes::copy_from_slice(chunk);
    while cli.session.queue_send(stream, bytes.clone()).is_err() {
      assert!(Instant::now() < deadline, "client queue_send timed out");
      cli.drive_once()?;
    }
  }
  cli.session.finish_stream(stream)?;

  while rx_done.try_recv().is_err() {
    assert!(Instant::now() < deadline, "client bulk transfer timed out");
    cli.drive_once()?;
  }
  cli.session.close(CloseReason::Normal, Instant::now());
  let _ = cli.drive_once();

  let (received, fin, srv_recv_li) = srv_thread
    .join()
    .map_err(|_| aok::anyhow!("server thread panicked"))??;

  assert!(fin, "server did not observe stream FIN");
  assert_eq!(received.len(), expected.len(), "byte count mismatch");
  assert_eq!(hash64(&received), expected_digest, "digest mismatch");
  assert_eq!(received, expected, "payload corruption detected");

  let min_paths = cli_ports.max(srv_ports);
  assert!(cli.session.path_cnt() >= min_paths);
  let delivered_li: Vec<u64> = (0..min_paths)
    .map(|id| cli.session.path_delivered(id))
    .collect();
  assert!(
    delivered_li.iter().all(|&d| d > 0),
    "not all {min_paths} paths carried acked traffic ({cli_ports}x{srv_ports}): {delivered_li:?}"
  );
  let active_srv_paths = srv_recv_li.iter().filter(|&&cnt| cnt > 0).count();
  assert!(
    active_srv_paths >= min_paths,
    "expected >= {min_paths} active server paths ({cli_ports}x{srv_ports}), got {srv_recv_li:?}"
  );
  OK
}

#[test]
fn loopback_4port_bulk_transfer() -> Void {
  run_loopback_transfer(PORT_CNT, PORT_CNT, BLOCK_CNT)
}

#[test]
fn loopback_asymmetric_multiport_no_blackhole() -> Void {
  run_loopback_transfer(3, 3, 8)?;
  run_loopback_transfer(4, 1, 8)?;
  run_loopback_transfer(1, 4, 8)?;
  OK
}

#[test]
fn plan_peer_port_expansion_keeps_all_arbitrary_ports_at_exact_path_max() -> Void {
  let cli_cfg = MpConfig {
    path_max: 4,
    ..Default::default()
  };
  let now = Instant::now();
  let cli_port_li = vec![41_001, 52_007, 39_113, 60_555];
  let srv_port_li = vec![49_102, 54_311, 38_219, 61_004];
  let entry_sa: SocketAddr = format!("127.0.0.1:{}", srv_port_li[0]).parse()?;
  let entry_addr = LinkAddr::from_socket_addr(entry_sa);

  let mut cli = MpSession::new(Role::Client, cli_cfg, cli_port_li, now)?;
  cli.register_peer_addr(entry_addr);
  let base_id = cli.add_path(0, entry_addr, now)?;
  assert_eq!(base_id, 0);

  let mut pkt_li = Vec::new();
  cli.poll_transmit(now, &mut |_, bytes: &[u8]| {
    pkt_li.push(bytes.to_vec());
    bytes.len()
  });
  let mut rd = Reader::new(&pkt_li[0]);
  let first_hdr = Header::decode(&mut rd)?;
  assert_eq!(first_hdr.kind, PacketKind::Hello);
  let Frame::Hello(hello) = Frame::decode(first_hdr.kind, &mut rd)? else {
    panic!("expected Hello frame");
  };

  let srv_cfg = MpConfig {
    path_max: 4,
    ..Default::default()
  };
  let srv = MpSession::new(Role::Server, srv_cfg, srv_port_li.clone(), now)?;
  let ack = HelloAck {
    nonce: [0x11; 16],
    nonce_echo: hello.nonce,
    conv_id: srv.conv(),
    port_li: srv_port_li.clone(),
    caps: CAP_MULTI_PATH | CAP_MTU_PROBE,
    mtu: 1472,
    init_wnd: 1024 * 1024,
    cc_mode: CongestionMode::Highspeed,
  };
  let mut wire = vec![0u8; 512];
  let wire_len = {
    let mut enc = Writer::new(&mut wire);
    Header::new(PacketKind::HelloAck, srv.conv(), 0, 1).encode(&mut enc)?;
    Frame::HelloAck(ack).encode(&mut enc)?;
    enc.position()
  };
  cli.on_datagram(0, &wire[..wire_len], now)?;
  assert!(cli.is_active());

  let extra = cli.plan_peer_port_expansion(entry_addr, 4);
  assert_eq!(extra.len(), 3);
  for (link_idx, addr) in &extra {
    cli.add_path(u16::try_from(*link_idx).expect("fits u16"), *addr, now)?;
  }
  let mut got_port_li: Vec<u16> = (0..cli.path_cnt())
    .filter_map(|id| cli.path_bind(id).map(|(_, a)| a.port_hint))
    .collect();
  got_port_li.sort_unstable();
  let mut expected_port_li = srv_port_li;
  expected_port_li.sort_unstable();
  assert_eq!(got_port_li, expected_port_li);
  OK
}
