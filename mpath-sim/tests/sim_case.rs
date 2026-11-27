use std::{net::Ipv4Addr, time::Duration};

use aok::{OK, Void, anyhow};
use bytes::Bytes;
use ihash::hash64;
use log_init::init as init_log;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_ctl::PeerEndpoint;
use mpath_link::{AsyncLink, Error as LinkError, LinkCaps, LinkKind, OwnedBuf};
use mpath_nat::NatType;
use mpath_punch::{
  Candidate, ConePuncher, PunchContext, PunchCoordinator, PunchMethod, PunchProfile, PunchStrategy,
  PunchedPath, SymPuncher, TcpPuncher,
};
use mpath_sim::{
  LinkProfile, RelayLink, SimControlPair, SimLink, SimNat, SimPage, SimPunchHost, SimWorld,
  drive_sessions, run_pair,
};

#[ctor::ctor(unsafe)]
fn _log_init() {
  init_log();
}

fn make_payload(len: usize, seed: u64) -> Vec<u8> {
  let mut out = Vec::with_capacity(len);
  let mut x = seed;
  while out.len() < len {
    x ^= x >> 12;
    x ^= x << 25;
    x ^= x >> 27;
    let b = x.wrapping_mul(0x2545_F491_4F6C_DD1D).to_le_bytes();
    let take = b.len().min(len - out.len());
    out.extend_from_slice(&b[..take]);
  }
  out
}

fn establish_and_transfer(
  world: &SimWorld,
  cli: &mut MpSession,
  srv: &mut MpSession,
  cli_link_li: &[SimLink],
  srv_link_li: &[SimLink],
  payload: &[u8],
  max_sim: Duration,
) -> aok::Result<Duration> {
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    if world.elapsed() > max_sim {
      return Err(anyhow!("handshake stalled at {:?}", world.elapsed()));
    }
    drive_sessions(world, cli, srv, cli_link_li, srv_link_li, step);
  }

  let start = world.elapsed();
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  let mut sent_off = 0usize;
  let chunk_sz = 64 * 1024;
  let mut rx_buf = Vec::with_capacity(payload.len());
  let mut fin = false;

  while !fin {
    if world.elapsed() > max_sim {
      return Err(anyhow!(
        "transfer timed out at {:?}: got {}/{}",
        world.elapsed(),
        rx_buf.len(),
        payload.len()
      ));
    }
    while sent_off < payload.len() {
      let end = (sent_off + chunk_sz).min(payload.len());
      match cli.queue_send(stream, Bytes::copy_from_slice(&payload[sent_off..end])) {
        Ok(_) => {
          sent_off = end;
          if sent_off == payload.len() {
            cli.finish_stream(stream)?;
          }
        }
        Err(_) => break,
      }
    }
    drive_sessions(world, cli, srv, cli_link_li, srv_link_li, step);
    while let Some(c) = srv.poll_chunk() {
      rx_buf.extend_from_slice(&c.data);
      if c.fin {
        fin = true;
      }
    }
  }
  assert_eq!(rx_buf.len(), payload.len());
  assert_eq!(hash64(&rx_buf), hash64(payload));
  assert_eq!(rx_buf, payload);
  Ok(world.elapsed().saturating_sub(start))
}

#[test]
fn wan_400ms_25pct_loss_multipath() -> Void {
  let world = SimWorld::new(0x0020_2601);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(200),
    jitter: Duration::from_millis(12),
    loss_ppm: 250_000,
    ..Default::default()
  };
  let n_a = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 1),
    profile,
  );
  let n_b = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  let mut cli_link_li = Vec::with_capacity(4);
  let mut srv_link_li = Vec::with_capacity(4);
  let mut cli_port_li = Vec::with_capacity(4);
  let mut srv_port_li = Vec::with_capacity(4);
  let mut srv_addr_li = Vec::with_capacity(4);
  for i in 0..4u16 {
    let cl = world.bind_socket(n_a, false, 40000 + i)?;
    let sl = world.bind_socket(n_b, false, 41000 + i)?;
    cli_port_li.push(40000 + i);
    srv_port_li.push(41000 + i);
    srv_addr_li.push(world.node_pub_addr(n_b, LinkKind::UdpV4, 41000 + i));
    cli_link_li.push(cl);
    srv_link_li.push(sl);
  }

  let cfg = MpConfig::default();
  let t0 = world.now();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), cli_port_li, t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, srv_port_li, t0)?;
  for (i, addr) in srv_addr_li.into_iter().enumerate() {
    cli.add_path_with_caps(i as u16, addr, LinkCaps::NONE, t0)?;
  }

  let payload = make_payload(1_500_000, 0xAAAA_BBBB);
  let elapsed = establish_and_transfer(
    &world,
    &mut cli,
    &mut srv,
    &cli_link_li,
    &srv_link_li,
    &payload,
    Duration::from_secs(90),
  )?;
  let rtx = cli.stats().retransmit_pkt_cnt;
  let mbps = (payload.len() as f64 * 8.0) / (elapsed.as_secs_f64().max(0.001) * 1_000_000.0);
  eprintln!(
    "[sim] wan_400ms_25pct_loss_multipath: elapsed={elapsed:?} goodput={mbps:.2}Mbps rtx={rtx}"
  );
  assert!(
    elapsed < Duration::from_secs(60),
    "slow recovery under 25% loss: {elapsed:?}"
  );
  OK
}

// 20 MiB moves past the ~0.9s 100ms-RTT Startup ramp so 4-path steady-state
// policer locking and striping are exercised beyond cold-start Amdahl limits.
const POLICER_PAYLOAD_BYTE: usize = 20 * 1024 * 1024;

fn run_policer_bench(path_cnt: usize) -> aok::Result<(Duration, u64, u64)> {
  let world = SimWorld::new(0x0020_2602);
  // 70 Mbps/sec stateless token bucket = 8.75 MB/s per 5-tuple UDP flow.
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(50),
    policer_bps: 8_750_000,
    policer_burst_byte: 32_768,
    ..Default::default()
  };
  let n_a = world.add_node_with_nat(
    SimNat::new(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 10)),
    profile,
    true,
  );
  let n_b = world.add_node_with_nat(
    SimNat::new(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 20)),
    profile,
    true,
  );

  let mut cli_link_li = Vec::with_capacity(path_cnt);
  let mut srv_link_li = Vec::with_capacity(path_cnt);
  let mut cli_port_li = Vec::with_capacity(path_cnt);
  let mut srv_port_li = Vec::with_capacity(path_cnt);
  let mut srv_addr_li = Vec::with_capacity(path_cnt);
  for i in 0..path_cnt {
    let off = i as u16;
    cli_link_li.push(world.bind_socket(n_a, false, 42000 + off)?);
    srv_link_li.push(world.bind_socket(n_b, false, 43000 + off)?);
    cli_port_li.push(42000 + off);
    srv_port_li.push(43000 + off);
    srv_addr_li.push(world.node_pub_addr(n_b, LinkKind::UdpV4, 43000 + off));
  }

  let cfg = MpConfig::default();
  let t0 = world.now();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), cli_port_li, t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, srv_port_li, t0)?;
  for (i, addr) in srv_addr_li.into_iter().enumerate() {
    cli.add_path_with_caps(i as u16, addr, LinkCaps::NONE, t0)?;
  }

  let payload = make_payload(POLICER_PAYLOAD_BYTE, 0x70_70_70);
  let dur = establish_and_transfer(
    &world,
    &mut cli,
    &mut srv,
    &cli_link_li,
    &srv_link_li,
    &payload,
    Duration::from_secs(30),
  )?;
  Ok((
    dur,
    cli.stats().retransmit_pkt_cnt,
    world.node_stat(n_a).drop_policer,
  ))
}

#[test]
fn isp_stateless_udp_policer_70mbps() -> Void {
  let (single_dur, single_rtx, single_drop) = run_policer_bench(1)?;
  let (quad_dur, quad_rtx, quad_drop_policer) = run_policer_bench(4)?;
  let single_mbps =
    (POLICER_PAYLOAD_BYTE as f64 * 8.0) / (single_dur.as_secs_f64().max(0.001) * 1e6);
  let quad_mbps = (POLICER_PAYLOAD_BYTE as f64 * 8.0) / (quad_dur.as_secs_f64().max(0.001) * 1e6);
  eprintln!(
    "[sim] isp_policer_70mbps: 1p={single_dur:?} ({single_mbps:.2}Mbps rtx={single_rtx} drop={single_drop}), \
     4p={quad_dur:?} ({quad_mbps:.2}Mbps rtx={quad_rtx} drop={quad_drop_policer})"
  );
  // 4-port striping must at least double throughput over single-flow policed ceiling
  // without per-path RTX inflation or spurious PTO/SACK storms.
  assert!(
    quad_dur.saturating_mul(2) <= single_dur,
    "4-path ({quad_dur:?}) failed to outpace 1-path ({single_dur:?}) under per-flow 70Mbps policer"
  );
  assert!(
    quad_rtx <= single_rtx.saturating_mul(4).saturating_add(256),
    "4-path RTX ({quad_rtx}) exceeded 4x single-path RTX ({single_rtx}) + 256 cliff margin"
  );
  assert!(
    quad_rtx <= quad_drop_policer.saturating_add(64),
    "spurious retransmissions detected: rtx={quad_rtx}, policer_drops={quad_drop_policer}"
  );
  let data_pkt_approx = (POLICER_PAYLOAD_BYTE / 1_300) as u64;
  assert!(
    quad_rtx * 100 <= data_pkt_approx * 23,
    "4-path policer retransmit storm: rtx={quad_rtx} / ~{data_pkt_approx} pkts"
  );
  OK
}

#[test]
fn wan_250ms_15pct_loss_high_bdp() -> Void {
  let world = SimWorld::new(0x0020_2606);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(125),
    jitter: Duration::from_millis(8),
    loss_ppm: 150_000,
    ..Default::default()
  };
  let n_a = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 81),
    profile,
  );
  let n_b = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 82),
    profile,
  );
  let mut cli_link_li = Vec::with_capacity(4);
  let mut srv_link_li = Vec::with_capacity(4);
  let mut cli_port_li = Vec::with_capacity(4);
  let mut srv_port_li = Vec::with_capacity(4);
  let mut srv_addr_li = Vec::with_capacity(4);
  for i in 0..4u16 {
    cli_link_li.push(world.bind_socket(n_a, false, 48000 + i)?);
    srv_link_li.push(world.bind_socket(n_b, false, 49000 + i)?);
    cli_port_li.push(48000 + i);
    srv_port_li.push(49000 + i);
    srv_addr_li.push(world.node_pub_addr(n_b, LinkKind::UdpV4, 49000 + i));
  }
  let cfg = MpConfig::default();
  let t0 = world.now();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), cli_port_li, t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, srv_port_li, t0)?;
  for (i, addr) in srv_addr_li.into_iter().enumerate() {
    cli.add_path_with_caps(i as u16, addr, LinkCaps::NONE, t0)?;
  }
  let payload = make_payload(4 * 1024 * 1024, 0x0002_5015);
  let elapsed = establish_and_transfer(
    &world,
    &mut cli,
    &mut srv,
    &cli_link_li,
    &srv_link_li,
    &payload,
    Duration::from_secs(60),
  )?;
  let mbps = (payload.len() as f64 * 8.0) / (elapsed.as_secs_f64().max(0.001) * 1e6);
  let rtx = cli.stats().retransmit_pkt_cnt;
  eprintln!(
    "[sim] wan_250ms_15pct_loss_high_bdp: elapsed={elapsed:?} goodput={mbps:.2}Mbps rtx={rtx}"
  );
  assert!(
    elapsed < Duration::from_secs(20),
    "250ms 15% loss too slow: {elapsed:?}"
  );
  OK
}

#[test]
fn shallow_buffer_policer_15mbps_no_storm() -> Void {
  let world = SimWorld::new(0x0020_2607);
  // 11ms RTT (local<->sea mirror) + 15 Mbps/flow UDP policer with 32 KiB burst.
  let profile = LinkProfile {
    prop_delay: Duration::from_nanos(5_500_000),
    policer_bps: 1_875_000,
    policer_burst_byte: 32_768,
    ..Default::default()
  };
  let n_a = world.add_node_with_nat(
    SimNat::new(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 91)),
    profile,
    true,
  );
  let n_b = world.add_node_with_nat(
    SimNat::new(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 92)),
    profile,
    true,
  );
  let mut cli_link_li = Vec::with_capacity(4);
  let mut srv_link_li = Vec::with_capacity(4);
  let mut cli_port_li = Vec::with_capacity(4);
  let mut srv_port_li = Vec::with_capacity(4);
  let mut srv_addr_li = Vec::with_capacity(4);
  for i in 0..4u16 {
    cli_link_li.push(world.bind_socket(n_a, false, 50000 + i)?);
    srv_link_li.push(world.bind_socket(n_b, false, 51000 + i)?);
    cli_port_li.push(50000 + i);
    srv_port_li.push(51000 + i);
    srv_addr_li.push(world.node_pub_addr(n_b, LinkKind::UdpV4, 51000 + i));
  }
  let cfg = MpConfig::default();
  let t0 = world.now();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), cli_port_li, t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, srv_port_li, t0)?;
  for (i, addr) in srv_addr_li.into_iter().enumerate() {
    cli.add_path_with_caps(i as u16, addr, LinkCaps::NONE, t0)?;
  }
  let payload = make_payload(8 * 1024 * 1024, 0x11_15_00);
  let elapsed = establish_and_transfer(
    &world,
    &mut cli,
    &mut srv,
    &cli_link_li,
    &srv_link_li,
    &payload,
    Duration::from_secs(30),
  )?;
  let rtx = cli.stats().retransmit_pkt_cnt;
  let drop_policer = world.node_stat(n_a).drop_policer;
  let data_pkts = (8 * 1024 * 1024) / 1_300;
  let mbps = (payload.len() as f64 * 8.0) / (elapsed.as_secs_f64().max(0.001) * 1e6);
  eprintln!(
    "[sim] shallow_buffer_policer_15mbps_no_storm: elapsed={elapsed:?} goodput={mbps:.2}Mbps rtx={rtx} (~{data_pkts} pkts, drop_policer={drop_policer})"
  );
  assert!(
    elapsed < Duration::from_secs(3),
    "shallow-buffer 15Mbps policer too slow: {elapsed:?}"
  );
  assert!(
    rtx <= drop_policer.saturating_add(64),
    "spurious retransmits detected: rtx={rtx} drop_policer={drop_policer}"
  );
  assert!(
    rtx * 100 <= data_pkts * 12,
    "shallow-buffer 15Mbps policer suffered retransmit storm: rtx={rtx} / ~{data_pkts} pkts"
  );
  OK
}

#[test]
fn nat_punch_4port_multipath_transfer() -> Void {
  let world = SimWorld::new(0x0020_2608);
  let nat_a = SimNat::new(NatType::PortRestricted, Ipv4Addr::new(198, 51, 100, 101));
  let nat_b = SimNat::new(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 102));
  punch_with_known_nat(
    &world,
    nat_a,
    nat_b,
    false,
    &ConePuncher {
      port_cnt: 4,
      ..ConePuncher::default()
    },
  )?;
  OK
}

#[test]
fn highspeed_and_smooth_coexistence() -> Void {
  let world = SimWorld::new(0x0020_2603);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(20),
    bw_bps: 2_000_000, // 2 MB/s shared DropTail FIFO bottleneck
    queue_byte_cap: 128 * 1024,
    ..Default::default()
  };
  let n_a = world.add_node(NatType::OpenInternet, Ipv4Addr::new(192, 0, 2, 1), profile);
  let n_b = world.add_node(NatType::OpenInternet, Ipv4Addr::new(192, 0, 2, 2), profile);
  let cli_link = world.bind_socket(n_a, false, 44000)?;
  let srv_link = world.bind_socket(n_b, false, 44001)?;
  let srv_addr = world.node_pub_addr(n_b, LinkKind::UdpV4, 44001);

  let cfg = MpConfig::default();
  let t0 = world.now();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![44000], t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![44001], t0)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, t0)?;

  let cli_li = [cli_link];
  let srv_li = [srv_link];
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_sessions(&world, &mut cli, &mut srv, &cli_li, &srv_li, step);
  }

  let high_expect = make_payload(1_536 * 1024, 0x1111_2222);
  let smooth_expect = make_payload(768 * 1024, 0x3333_4444);
  let high_id = cli.open_stream(StreamClass::Highspeed, true);
  let smooth_id = cli.open_stream(StreamClass::Smooth, true);
  let mut high_off = 0usize;
  let mut smooth_off = 0usize;
  let mut got_high = Vec::with_capacity(high_expect.len());
  let mut got_smooth = Vec::with_capacity(smooth_expect.len());
  let mut high_fin = false;
  let mut smooth_fin = false;
  let mut smooth_at_high_done = None;

  while !(high_fin && smooth_fin) {
    assert!(
      world.elapsed() < Duration::from_secs(30),
      "coexistence timed out"
    );
    if high_off < high_expect.len() {
      let end = (high_off + 32 * 1024).min(high_expect.len());
      if cli
        .queue_send(high_id, Bytes::copy_from_slice(&high_expect[high_off..end]))
        .is_ok()
      {
        high_off = end;
        if high_off == high_expect.len() {
          cli.finish_stream(high_id)?;
        }
      }
    }
    if smooth_off < smooth_expect.len() {
      let end = (smooth_off + 32 * 1024).min(smooth_expect.len());
      if cli
        .queue_send(
          smooth_id,
          Bytes::copy_from_slice(&smooth_expect[smooth_off..end]),
        )
        .is_ok()
      {
        smooth_off = end;
        if smooth_off == smooth_expect.len() {
          cli.finish_stream(smooth_id)?;
        }
      }
    }
    drive_sessions(&world, &mut cli, &mut srv, &cli_li, &srv_li, step);
    while let Some(chunk) = srv.poll_chunk() {
      if chunk.stream == high_id {
        got_high.extend_from_slice(&chunk.data);
        if chunk.fin {
          high_fin = true;
          smooth_at_high_done.get_or_insert(got_smooth.len());
        }
      } else if chunk.stream == smooth_id {
        got_smooth.extend_from_slice(&chunk.data);
        if chunk.fin {
          smooth_fin = true;
        }
      }
    }
  }

  assert_eq!(hash64(&got_high), hash64(&high_expect));
  assert_eq!(hash64(&got_smooth), hash64(&smooth_expect));
  let smooth_done_pct = smooth_at_high_done.unwrap_or(0) * 100 / smooth_expect.len();
  assert!(
    smooth_done_pct < 90,
    "smooth did not yield while foreground highspeed saturated bottleneck ({smooth_done_pct}%)"
  );
  OK
}

#[test]
fn nat_matrix_punch_cone_sym_tcp() -> Void {
  let world = SimWorld::new(0x0020_2604);

  // 1. Cone <-> PortRestricted
  {
    let n_a = SimNat::new(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 31));
    let n_b = SimNat::new(NatType::PortRestricted, Ipv4Addr::new(198, 51, 100, 32));
    punch_with_known_nat(
      &world,
      n_a,
      n_b,
      false,
      &ConePuncher {
        port_cnt: 2,
        ..ConePuncher::default()
      },
    )?;
  }

  // 2. SymToCone: SymmetricEasyInc <-> PortRestricted
  {
    let n_a = SimNat::new(NatType::SymmetricEasyInc, Ipv4Addr::new(198, 51, 100, 41));
    let n_b = SimNat::new(NatType::PortRestricted, Ipv4Addr::new(198, 51, 100, 42));
    punch_with_known_nat(&world, n_a, n_b, false, &SymPuncher::sym_to_cone())?;
  }

  // 3. BothEasySym: SymmetricEasyInc <-> SymmetricEasyInc
  {
    let n_a = SimNat::new(NatType::SymmetricEasyInc, Ipv4Addr::new(198, 51, 100, 51));
    let n_b = SimNat::new(NatType::SymmetricEasyInc, Ipv4Addr::new(198, 51, 100, 52));
    punch_with_known_nat(&world, n_a, n_b, false, &SymPuncher::both_easy_sym())?;
  }

  // 4. TcpSimOpen behind PortRestricted
  {
    let n_a = SimNat::new(NatType::PortRestricted, Ipv4Addr::new(198, 51, 100, 61));
    let n_b = SimNat::new(NatType::PortRestricted, Ipv4Addr::new(198, 51, 100, 62));
    punch_with_known_nat(&world, n_a, n_b, true, &TcpPuncher::default())?;
  }

  // 5. Hard Symmetric <-> Hard Symmetric negotiates RelayOnly and succeeds via RelayLink.
  {
    let prof = LinkProfile::default();
    let n_a = world.add_node(NatType::Symmetric, Ipv4Addr::new(198, 51, 100, 71), prof);
    let n_b = world.add_node(NatType::Symmetric, Ipv4Addr::new(198, 51, 100, 72), prof);
    let n_r = world.add_node(NatType::OpenInternet, Ipv4Addr::new(203, 0, 113, 1), prof);
    let (sig_a, sig_b) = SimControlPair::new(
      &world,
      PeerEndpoint::relay(b"a"),
      PeerEndpoint::relay(b"b"),
      Duration::from_millis(10),
    );
    let prof_a = PunchProfile::new(NatType::Symmetric, 0, 800, Vec::new());
    let prof_b = PunchProfile::new(NatType::Symmetric, 0, 200, Vec::new());
    let (neg_a, neg_b) = run_pair(
      &world,
      PunchCoordinator::negotiate(&sig_a, &prof_a, 1),
      PunchCoordinator::negotiate(&sig_b, &prof_b, 2),
      Duration::from_secs(1),
    )?;
    assert_eq!(neg_a?.1, PunchMethod::RelayOnly);
    assert_eq!(neg_b?.1, PunchMethod::RelayOnly);

    let r_sock = world.bind_socket(n_r, false, 3478)?;
    let sock_a = world.bind_socket(n_a, false, 45000)?;
    let sock_b = world.bind_socket(n_b, false, 45000)?;
    let r_addr = world.node_pub_addr(n_r, LinkKind::UdpV4, 3478);

    // Open Symmetric NAT pinholes toward relay and let relay learn B's mapped address.
    world.send_via(&sock_b, &r_addr, b"reg-b")?;
    let (reg_res, noop_res) = run_pair(
      &world,
      async {
        let (res, _) = r_sock.recv_from(SimPage::new(64)).await;
        res.map(|(_, addr)| addr)
      },
      async { OK },
      Duration::from_secs(1),
    )?;
    noop_res?;
    let b_ext = reg_res?;

    let p_a = world.node_pub_addr(n_a, LinkKind::UdpV4, 45000);
    let relay_a = RelayLink::new(sock_a, r_addr, b_ext, 0x4001);
    let relay_b = RelayLink::new(sock_b, r_addr, p_a, 0x4001);
    assert!(relay_a.meta().caps.contains(LinkCaps::MULTIPLEX_RELAY));

    let msg = b"sym-sym-relay-verified";
    let mut tx_page = SimPage::new(128);
    OwnedBuf::copy_from(&mut tx_page, msg);
    let relay_fut = async {
      let (res, _) = relay_a.send_to(&b_ext, tx_page).await;
      res?;
      Ok::<_, LinkError>(())
    };
    let fwd_fut = async {
      let (res, mut page) = r_sock.recv_from(SimPage::new(128)).await;
      let (n, _src_ext) = res?;
      page.0.truncate(n);
      let (sres, _) = r_sock.send_to(&b_ext, page).await;
      sres?;
      Ok::<_, LinkError>(())
    };
    // Pump A -> Relay -> B.
    let (r1, r2) = run_pair(&world, relay_fut, fwd_fut, Duration::from_secs(1))?;
    r1?;
    r2?;
    let ((rx_res, out), rx_noop) = run_pair(
      &world,
      relay_b.recv_from(SimPage::new(128)),
      async { OK },
      Duration::from_secs(1),
    )?;
    rx_noop?;
    let (len, _) = rx_res?;
    assert_eq!(&out.0[..len], msg);
  }

  OK
}

fn punch_with_known_nat<P: PunchStrategy<SimPunchHost>>(
  world: &SimWorld,
  nat_a: SimNat,
  nat_b: SimNat,
  is_tcp: bool,
  strat: &P,
) -> Void {
  let type_a = nat_a.nat;
  let stride_a = nat_a.stride;
  let type_b = nat_b.nat;
  let stride_b = nat_b.stride;
  let prof = LinkProfile {
    prop_delay: Duration::from_millis(15),
    ..Default::default()
  };
  let n_a = world.add_node_with_nat(nat_a, prof, false);
  let n_b = world.add_node_with_nat(nat_b, prof, false);
  let host_a = world.host(n_a);
  let host_b = world.host(n_b);
  let (sig_a, sig_b) = SimControlPair::new(
    world,
    PeerEndpoint::yggdrasil(b"node-a"),
    PeerEndpoint::yggdrasil(b"node-b"),
    Duration::from_millis(10),
  );

  let probe_a = world.bind_socket(n_a, is_tcp, 0)?;
  let probe_b = world.bind_socket(n_b, is_tcp, 0)?;
  let ext_a = world.stun_reflect(&probe_a);
  let ext_b = world.stun_reflect(&probe_b);
  let local_a = probe_a.meta().local;
  let local_b = probe_b.meta().local;

  let prof_a = PunchProfile::new(
    type_a,
    stride_a,
    999,
    vec![
      Candidate {
        addr: ext_a,
        priority: 100,
        reflexive: true,
      },
      Candidate {
        addr: local_a,
        priority: 50,
        reflexive: false,
      },
    ],
  );
  let prof_b = PunchProfile::new(
    type_b,
    stride_b,
    500,
    vec![
      Candidate {
        addr: ext_b,
        priority: 100,
        reflexive: true,
      },
      Candidate {
        addr: local_b,
        priority: 50,
        reflexive: false,
      },
    ],
  );

  let (neg_a, neg_b) = run_pair(
    world,
    PunchCoordinator::negotiate(&sig_a, &prof_a, 1),
    PunchCoordinator::negotiate(&sig_b, &prof_b, 2),
    Duration::from_secs(2),
  )?;
  let (seen_b, _, role_a) = neg_a?;
  let (seen_a, _, role_b) = neg_b?;

  let coord_a = PunchCoordinator::new();
  let coord_b = PunchCoordinator::new();
  let ctx_a = PunchContext::new(
    &host_a,
    &sig_a,
    0xDEAD_C0DE,
    &prof_a,
    &seen_b,
    Duration::from_secs(4),
  );
  let ctx_b = PunchContext::new(
    &host_b,
    &sig_b,
    0xDEAD_C0DE,
    &prof_b,
    &seen_a,
    Duration::from_secs(4),
  );
  let (res_a, res_b) = run_pair(
    world,
    coord_a.run_strategy(1, role_a, &ctx_a, strat),
    coord_b.run_strategy(2, role_b, &ctx_b, strat),
    Duration::from_secs(5),
  )?;
  let path_a_li: Vec<PunchedPath<SimLink>> = res_a?;
  let path_b_li: Vec<PunchedPath<SimLink>> = res_b?;
  assert!(!path_a_li.is_empty());
  assert!(!path_b_li.is_empty());

  let cli_link_li: Vec<SimLink> = path_a_li.iter().map(|p| p.link.clone()).collect();
  let srv_link_li: Vec<SimLink> = path_b_li.iter().map(|p| p.link.clone()).collect();
  let cli_port_li: Vec<u16> = path_a_li
    .iter()
    .map(|p| p.link.meta().local.port_hint)
    .filter(|&port| port != 0)
    .collect();
  let srv_port_li: Vec<u16> = path_b_li
    .iter()
    .map(|p| p.link.meta().local.port_hint)
    .filter(|&port| port != 0)
    .collect();

  let cfg = MpConfig::default();
  let t0 = world.now();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), cli_port_li, t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, srv_port_li, t0)?;
  for (i, path) in path_a_li.iter().enumerate() {
    cli.add_path_with_caps(i as u16, path.remote, path.link.meta().caps, t0)?;
  }
  for path in &path_b_li {
    srv.register_peer_addr(path.remote);
  }

  let payload = make_payload(64 * 1024, 0xCAFE_BEEF);
  let _ = establish_and_transfer(
    world,
    &mut cli,
    &mut srv,
    &cli_link_li,
    &srv_link_li,
    &payload,
    Duration::from_secs(10),
  )?;
  if is_tcp {
    assert_eq!(cli.stats().retransmit_pkt_cnt, 0);
  }
  OK
}

#[test]
fn udp_blocked_fallback_to_tcp_reliable_stream() -> Void {
  let world = SimWorld::new(0x0020_2605);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(35),
    block_udp: true,
    ..Default::default()
  };
  let n_a = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(203, 0, 113, 11),
    profile,
  );
  let n_b = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(203, 0, 113, 12),
    profile,
  );

  // Confirm UDP attempts are dropped cleanly by firewall profile.
  let udp_a = world.bind_socket(n_a, false, 46000)?;
  let _udp_b = world.bind_socket(n_b, false, 46001)?;
  let udp_dst = world.node_pub_addr(n_b, LinkKind::UdpV4, 46001);
  world.send_via(&udp_a, &udp_dst, b"udp-probe")?;
  assert!(world.node_stat(n_a).drop_blocked > 0);

  // Fallback to TCP RELIABLE_STREAM carrier and complete 512 KiB stream with 0 packet rtx.
  let tcp_a = world.bind_socket(n_a, true, 47000)?;
  let tcp_b = world.bind_socket(n_b, true, 47001)?;
  let tcp_dst = world.node_pub_addr(n_b, LinkKind::TcpV4, 47001);
  assert!(tcp_a.meta().caps.contains(LinkCaps::RELIABLE_STREAM));

  let cfg = MpConfig::default();
  let t0 = world.now();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![47000], t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![47001], t0)?;
  cli.add_path_with_caps(0, tcp_dst, tcp_a.meta().caps, t0)?;

  let payload = make_payload(512 * 1024, 0xFACE_0005);
  let _ = establish_and_transfer(
    &world,
    &mut cli,
    &mut srv,
    &[tcp_a],
    &[tcp_b],
    &payload,
    Duration::from_secs(20),
  )?;
  assert_eq!(cli.stats().retransmit_pkt_cnt, 0);
  OK
}

#[test]
fn lossy_jittered_tcp_carrier_completes() -> Void {
  let world = SimWorld::new(0x0020_2616);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    jitter: Duration::from_millis(8),
    loss_ppm: 40_000,
    tcp_rto: Duration::from_millis(80),
    ..Default::default()
  };
  let n_a = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 71),
    profile,
  );
  let n_b = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 72),
    profile,
  );

  let tcp_a = world.bind_socket(n_a, true, 48010)?;
  let tcp_b = world.bind_socket(n_b, true, 48011)?;
  let tcp_dst = world.node_pub_addr(n_b, LinkKind::TcpV4, 48011);

  let cfg = MpConfig::default();
  let t0 = world.now();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![48010], t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![48011], t0)?;
  cli.add_path_with_caps(0, tcp_dst, tcp_a.meta().caps, t0)?;

  let payload = make_payload(256 * 1024, 0x2026_160F);
  let elapsed = establish_and_transfer(
    &world,
    &mut cli,
    &mut srv,
    &[tcp_a],
    &[tcp_b],
    &payload,
    Duration::from_secs(40),
  )?;
  let tcp_rto = world.node_stat(n_a).tcp_rto;
  eprintln!("[sim] lossy_jittered_tcp_carrier: elapsed={elapsed:?} tcp_rto={tcp_rto}");
  assert!(tcp_rto > 0, "lossy TCP carrier never retransmitted");
  assert_eq!(
    cli.stats().retransmit_pkt_cnt,
    0,
    "reliable carrier leaked packet-level retransmits"
  );
  OK
}
