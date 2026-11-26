use std::{net::Ipv4Addr, time::Duration};

use aok::{OK, Void, anyhow};
use bytes::Bytes;
use ctor::ctor;
use ihash::hash64;
use log_init::init as init_log;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimLink, SimNat, SimWorld, drive_sessions};

#[ctor(unsafe)]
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

/// N simulated paths with their paired client/server sessions.
struct SimPair {
  cli: MpSession,
  srv: MpSession,
  cli_link_li: Vec<SimLink>,
  srv_link_li: Vec<SimLink>,
}

/// Binds one UDP socket per port on each side and registers every server port
/// as a client path.
fn setup_pair(
  world: &SimWorld,
  cli_node: usize,
  srv_node: usize,
  cli_port_li: &[u16],
  srv_port_li: &[u16],
) -> aok::Result<SimPair> {
  let cli_link_li: Vec<SimLink> = cli_port_li
    .iter()
    .map(|&port| world.bind_socket(cli_node, false, port))
    .collect::<Result<_, _>>()?;
  let srv_link_li: Vec<SimLink> = srv_port_li
    .iter()
    .map(|&port| world.bind_socket(srv_node, false, port))
    .collect::<Result<_, _>>()?;
  let cfg = MpConfig::default();
  let t0 = world.now();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), cli_port_li.to_vec(), t0)?;
  let srv = MpSession::new(Role::Server, cfg, srv_port_li.to_vec(), t0)?;
  for (i, &port) in srv_port_li.iter().enumerate() {
    let addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, port);
    cli.add_path_with_caps(i as u16, addr, LinkCaps::NONE, t0)?;
  }
  Ok(SimPair {
    cli,
    srv,
    cli_link_li,
    srv_link_li,
  })
}

/// Pumps both sessions until the handshake reaches `Active` or `max_sim` lapses.
fn pump_handshake(world: &SimWorld, pair: &mut SimPair, max_sim: Duration) -> aok::Result<()> {
  let step = Duration::from_millis(2);
  while !pair.cli.is_active() || !pair.srv.is_active() {
    if world.elapsed() > max_sim {
      return Err(anyhow!("handshake stalled at {:?}", world.elapsed()));
    }
    drive_sessions(
      world,
      &mut pair.cli,
      &mut pair.srv,
      &pair.cli_link_li,
      &pair.srv_link_li,
      step,
    );
  }
  Ok(())
}

/// Runs handshake plus one ordered transfer, invoking `trigger` once the
/// receiver has observed `trigger_at` bytes, and verifies byte-exact delivery.
fn run_pair_transfer(
  world: &SimWorld,
  pair: &mut SimPair,
  payload: &[u8],
  max_sim: Duration,
  trigger_at: usize,
  mut trigger: impl FnMut(&SimWorld, &SimLink, &SimLink),
) -> aok::Result<Duration> {
  pump_handshake(world, pair, max_sim)?;
  let step = Duration::from_millis(2);

  let start = world.elapsed();
  let stream = pair.cli.open_stream(StreamClass::Highspeed, true);
  let chunk_sz = 64 * 1024;
  let mut sent_off = 0usize;
  let mut rx_buf = Vec::with_capacity(payload.len());
  let mut fin = false;
  let mut fired = false;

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
      match pair
        .cli
        .queue_send(stream, Bytes::copy_from_slice(&payload[sent_off..end]))
      {
        Ok(_) => {
          sent_off = end;
          if sent_off == payload.len() {
            pair.cli.finish_stream(stream)?;
          }
        }
        Err(_) => break,
      }
    }
    drive_sessions(
      world,
      &mut pair.cli,
      &mut pair.srv,
      &pair.cli_link_li,
      &pair.srv_link_li,
      step,
    );
    while let Some(chunk) = pair.srv.poll_chunk() {
      rx_buf.extend_from_slice(&chunk.data);
      if chunk.fin {
        fin = true;
      }
    }
    if !fired && rx_buf.len() >= trigger_at {
      fired = true;
      trigger(world, &pair.cli_link_li[0], &pair.srv_link_li[0]);
    }
  }
  assert_eq!(rx_buf, payload, "received payload differs");
  assert_eq!(hash64(&rx_buf), hash64(payload), "payload hash mismatch");
  Ok(world.elapsed().saturating_sub(start))
}

#[test]
fn mid_transfer_path_blackout_failover() -> Void {
  let world = SimWorld::new(0x0020_2611);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    loss_ppm: 10_000,
    ..Default::default()
  };
  let n_a = world.add_node_with_nat(
    SimNat::new(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 11)),
    profile,
    true,
  );
  let n_b = world.add_node_with_nat(
    SimNat::new(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 12)),
    profile,
    true,
  );
  let mut pair = setup_pair(&world, n_a, n_b, &[46000, 46001], &[47000, 47001])?;

  let payload = make_payload(2 * 1024 * 1024, 0x2026_110A);
  let elapsed = run_pair_transfer(
    &world,
    &mut pair,
    &payload,
    Duration::from_secs(30),
    payload.len() / 4,
    |world, cli_link, srv_link| {
      world.set_socket_blackout(cli_link, true);
      world.set_socket_blackout(srv_link, true);
    },
  )?;

  let drop_blackout = world.node_stat(n_a).drop_blackout;
  let p0 = pair.cli.path_delivered(0);
  let p1 = pair.cli.path_delivered(1);
  let rtx = pair.cli.stats().retransmit_pkt_cnt;
  eprintln!(
    "[sim] mid_transfer_path_blackout_failover: elapsed={elapsed:?} drop_blackout={drop_blackout} p0={p0} p1={p1} rtx={rtx}"
  );
  assert!(
    elapsed < Duration::from_secs(15),
    "blackout failover too slow: {elapsed:?}"
  );
  assert!(
    drop_blackout > 0,
    "no blackout drops observed: {drop_blackout}"
  );
  assert!(p1 > 0, "failover path carried no data: {p1}");
  OK
}

#[test]
fn mid_transfer_nat_rebind_migration() -> Void {
  let world = SimWorld::new(0x0020_2612);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(35),
    loss_ppm: 5_000,
    ..Default::default()
  };
  // Cone NAT: endpoint-independent mapping for the roaming client.
  let n_a = world.add_node_with_nat(
    SimNat::new(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 31)),
    profile,
    true,
  );
  let n_b = world.add_node_with_nat(
    SimNat::new(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 32)),
    profile,
    true,
  );
  let mut pair = setup_pair(&world, n_a, n_b, &[46100, 46101], &[47100, 47101])?;

  let payload = make_payload(2 * 1024 * 1024, 0x2026_120B);
  let elapsed = run_pair_transfer(
    &world,
    &mut pair,
    &payload,
    Duration::from_secs(35),
    payload.len() * 3 / 10,
    |world, _, _| world.rebind_nat(n_a, Ipv4Addr::new(203, 0, 113, 99)),
  )?;

  let rtx = pair.cli.stats().retransmit_pkt_cnt;
  eprintln!("[sim] mid_transfer_nat_rebind_migration: elapsed={elapsed:?} rtx={rtx}");
  assert!(
    elapsed < Duration::from_secs(20),
    "NAT rebind migration too slow: {elapsed:?}"
  );
  OK
}

#[test]
fn heterogeneous_fast_policed_and_slow_lossy_path() -> Void {
  let world = SimWorld::new(0x0020_2613);
  let n_a = world.add_node_with_nat(
    SimNat::new(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 41)),
    LinkProfile::default(),
    true,
  );
  let n_b = world.add_node_with_nat(
    SimNat::new(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 42)),
    LinkProfile::default(),
    true,
  );
  let mut pair = setup_pair(&world, n_a, n_b, &[46200, 46201], &[47200, 47201])?;

  let fast = LinkProfile {
    prop_delay: Duration::from_millis(25),
    policer_bps: 4_000_000,
    policer_burst_byte: 24_576,
    ..Default::default()
  };
  world.set_socket_profile(&pair.cli_link_li[0], fast);
  world.set_socket_profile(&pair.srv_link_li[0], fast);
  let slow = LinkProfile {
    prop_delay: Duration::from_millis(140),
    jitter: Duration::from_millis(15),
    loss_ppm: 80_000,
    ..Default::default()
  };
  world.set_socket_profile(&pair.cli_link_li[1], slow);
  world.set_socket_profile(&pair.srv_link_li[1], slow);

  let payload = make_payload(4 * 1024 * 1024, 0x2026_130D);
  let elapsed = run_pair_transfer(
    &world,
    &mut pair,
    &payload,
    Duration::from_secs(25),
    usize::MAX,
    |_, _, _| {},
  )?;

  let mbps = (payload.len() as f64 * 8.0) / (elapsed.as_secs_f64().max(0.001) * 1_000_000.0);
  let p0 = pair.cli.path_delivered(0);
  let p1 = pair.cli.path_delivered(1);
  let rtx = pair.cli.stats().retransmit_pkt_cnt;
  eprintln!(
    "[sim] heterogeneous_fast_policed_and_slow_lossy_path: elapsed={elapsed:?} goodput={mbps:.2}Mbps p0={p0} p1={p1} rtx={rtx}"
  );
  assert!(
    elapsed < Duration::from_secs(12),
    "heterogeneous paths too slow: {elapsed:?}"
  );
  let data_pkt_approx = payload.len() as u64 / 1300;
  assert!(
    rtx <= data_pkt_approx / 2,
    "excessive RTX: rtx={rtx} / ~{data_pkt_approx}"
  );
  OK
}

/// One small stream tracked by the tail-latency scenario.
struct SmallStream {
  id: u32,
  opened_at: Duration,
  expect: Vec<u8>,
  got: Vec<u8>,
  fin: bool,
}

const SMALL_STREAM_BYTE: usize = 4096;
const SMALL_STREAM_CNT: usize = 16;
const STREAM_PER_BATCH: usize = 4;
const BATCH_CNT: usize = SMALL_STREAM_CNT / STREAM_PER_BATCH;
const SMALL_STREAM_BUDGET: Duration = Duration::from_secs(12);
const SMALL_STREAM_SEED: u64 = 0x2026_1400;

#[test]
fn heavy_tail_ack_compression_small_stream_tail() -> Void {
  let world = SimWorld::new(0x0020_2614);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(60),
    jitter: Duration::from_millis(10),
    heavy_tail_ppm: 20_000,
    heavy_tail_delay: Duration::from_millis(120),
    ack_compress_span: Duration::from_millis(25),
    loss_ppm: 30_000,
    ..Default::default()
  };
  let n_a = world.add_node_with_nat(
    SimNat::new(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 51)),
    profile,
    true,
  );
  let n_b = world.add_node_with_nat(
    SimNat::new(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 52)),
    profile,
    true,
  );
  let mut pair = setup_pair(&world, n_a, n_b, &[46300, 46301], &[47300, 47301])?;
  pump_handshake(&world, &mut pair, SMALL_STREAM_BUDGET)?;

  let step = Duration::from_millis(2);
  let total_start = world.elapsed();
  let deadline = total_start + SMALL_STREAM_BUDGET;
  let mut dur_li = Vec::with_capacity(SMALL_STREAM_CNT);
  let mut stream_idx = 0usize;

  for batch in 0..BATCH_CNT {
    let mut batch_li = Vec::with_capacity(STREAM_PER_BATCH);
    for _ in 0..STREAM_PER_BATCH {
      let expect = make_payload(SMALL_STREAM_BYTE, SMALL_STREAM_SEED + stream_idx as u64);
      stream_idx += 1;
      let id = pair.cli.open_stream(StreamClass::Smooth, true);
      pair.cli.queue_send(id, Bytes::copy_from_slice(&expect))?;
      pair.cli.finish_stream(id)?;
      batch_li.push(SmallStream {
        id,
        opened_at: world.elapsed(),
        expect,
        got: Vec::with_capacity(SMALL_STREAM_BYTE),
        fin: false,
      });
    }

    while batch_li.iter().any(|s| !s.fin) {
      if world.elapsed() > deadline {
        return Err(anyhow!(
          "small-stream batch {batch} stalled at {:?}",
          world.elapsed()
        ));
      }
      drive_sessions(
        &world,
        &mut pair.cli,
        &mut pair.srv,
        &pair.cli_link_li,
        &pair.srv_link_li,
        step,
      );
      while let Some(chunk) = pair.srv.poll_chunk() {
        let Some(s) = batch_li.iter_mut().find(|s| s.id == chunk.stream) else {
          continue;
        };
        s.got.extend_from_slice(&chunk.data);
        if chunk.fin && !s.fin {
          s.fin = true;
          dur_li.push(world.elapsed().saturating_sub(s.opened_at));
        }
      }
    }

    for s in &batch_li {
      assert_eq!(
        s.got.len(),
        s.expect.len(),
        "stream {} length mismatch",
        s.id
      );
      assert_eq!(s.got, s.expect, "stream {} payload differs", s.id);
      assert_eq!(
        hash64(&s.got),
        hash64(&s.expect),
        "stream {} payload hash mismatch",
        s.id
      );
    }
  }

  let total_elapsed = world.elapsed().saturating_sub(total_start);
  let rtx = pair.cli.stats().retransmit_pkt_cnt;
  dur_li.sort_unstable();
  let p95 = dur_li[(dur_li.len() * 95 / 100).min(dur_li.len() - 1)];
  let max_dur = dur_li[dur_li.len() - 1];
  eprintln!(
    "[sim] heavy_tail_ack_compression_small_stream_tail: total={total_elapsed:?} p95={p95:?} max={max_dur:?} rtx={rtx}"
  );
  assert!(
    max_dur < Duration::from_secs(3),
    "small-stream tail too slow: {max_dur:?}"
  );
  assert!(
    total_elapsed < Duration::from_secs(12),
    "small-stream total too slow: {total_elapsed:?}"
  );
  OK
}

#[test]
fn cross_pacific_policed_lossy_wan() -> Void {
  let world = SimWorld::new(0x0020_2615);
  // Combined real-WAN profile calibrated from observed c1->sea / n1->sea
  // cross-Pacific links: ~100 ms one-way delay, 8% loss, 4 Mbps policer per flow.
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(100),
    jitter: Duration::from_millis(12),
    loss_ppm: 80_000,
    policer_bps: 500_000,
    policer_burst_byte: 24_576,
    ..Default::default()
  };
  // Per-flow policing: 4 flows at 4 Mbps each yield ~16 Mbps aggregate capacity.
  let n_a = world.add_node_with_nat(
    SimNat::new(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 61)),
    profile,
    true,
  );
  let n_b = world.add_node_with_nat(
    SimNat::new(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 62)),
    profile,
    true,
  );
  let cli_port_li = [46400, 46401, 46402, 46403];
  let srv_port_li = [47400, 47401, 47402, 47403];
  let mut pair = setup_pair(&world, n_a, n_b, &cli_port_li, &srv_port_li)?;

  let payload = make_payload(4 * 1024 * 1024, 0x2026_150E);
  let elapsed = run_pair_transfer(
    &world,
    &mut pair,
    &payload,
    Duration::from_secs(20),
    usize::MAX,
    |_, _, _| {},
  )?;

  let stat_a = world.node_stat(n_a);
  let net_drop = stat_a.drop_random + stat_a.drop_policer;
  let mbps = (payload.len() as f64 * 8.0) / (elapsed.as_secs_f64().max(0.001) * 1_000_000.0);
  let rtx = pair.cli.stats().retransmit_pkt_cnt;
  let data_pkt_approx = payload.len() as u64 / 1300;
  let rtx_ratio = rtx as f64 / data_pkt_approx.max(1) as f64;
  let delivered_li: Vec<u64> = (0..pair.cli.path_cnt())
    .map(|id| pair.cli.path_delivered(id))
    .collect();
  eprintln!(
    "[sim] cross_pacific_policed_lossy_wan: elapsed={elapsed:?} goodput={mbps:.2}Mbps rtx={rtx} rtx_ratio={rtx_ratio:.3} drop_random={} drop_policer={} delivered={delivered_li:?}",
    stat_a.drop_random, stat_a.drop_policer
  );
  assert!(
    elapsed < Duration::from_secs(12),
    "cross-Pacific policed WAN too slow: {elapsed:?}"
  );
  assert!(
    mbps >= 5.0,
    "insufficient multi-path goodput under policed 8% loss: {mbps:.2} Mbps"
  );
  // 1-RTT cold-start policer overshoot plus 8% random loss repairs roughly 49%
  // of packets over a 4 MiB burst; the spurious-RTX ceiling still bounds
  // retransmissions to real forward drops plus a small slack.
  assert!(
    rtx_ratio <= 0.55,
    "excessive retransmits: rtx={rtx} ratio={rtx_ratio:.3} net_drop={net_drop}"
  );
  assert!(
    rtx <= net_drop.saturating_add(data_pkt_approx / 5),
    "spurious RTX spike: rtx={rtx} net_drop={net_drop}"
  );
  assert!(
    delivered_li.iter().filter(|&&b| b > 0).count() >= 3,
    "expected >= 3 active paths, got {delivered_li:?}"
  );
  OK
}

#[test]
fn heterogeneous_public_wan_overlay_1280_multipath() -> Void {
  let world = SimWorld::new(0x0020_2617);
  let base = LinkProfile::default();
  let n_a = world.add_node(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 81), base);
  let n_b = world.add_node(NatType::OpenInternet, Ipv4Addr::new(198, 51, 100, 82), base);

  let cli_port_li = [49000u16, 49001, 49002, 49003];
  let srv_port_li = [49100u16, 49101, 49102, 49103];
  let mut cli_link_li = Vec::with_capacity(4);
  let mut srv_link_li = Vec::with_capacity(4);
  for i in 0..4 {
    // Paths 0..2 are public WAN; paths 2..4 emulate a 1280-byte overlay.
    let mtu = if i < 2 { 1472 } else { 1280 };
    cli_link_li.push(world.bind_socket_with_mtu(n_a, false, cli_port_li[i], mtu)?);
    srv_link_li.push(world.bind_socket_with_mtu(n_b, false, srv_port_li[i], mtu)?);
  }

  let public = LinkProfile {
    prop_delay: Duration::from_millis(90),
    jitter: Duration::from_millis(10),
    loss_ppm: 20_000,
    ..Default::default()
  };
  let overlay = LinkProfile {
    prop_delay: Duration::from_millis(50),
    jitter: Duration::from_millis(5),
    loss_ppm: 5_000,
    mtu: 1280,
    ..Default::default()
  };
  for i in 0..4 {
    let profile = if i < 2 { public } else { overlay };
    world.set_socket_profile(&cli_link_li[i], profile);
    world.set_socket_profile(&srv_link_li[i], profile);
  }

  let cfg = MpConfig {
    mtu_base: 1200,
    mtu_max: 1280,
    ..Default::default()
  };
  let t0 = world.now();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), cli_port_li.to_vec(), t0)?;
  let srv = MpSession::new(Role::Server, cfg, srv_port_li.to_vec(), t0)?;
  for (i, &port) in srv_port_li.iter().enumerate() {
    let addr = world.node_pub_addr(n_b, LinkKind::UdpV4, port);
    cli.add_path_with_caps(i as u16, addr, LinkCaps::NONE, t0)?;
  }
  let mut pair = SimPair {
    cli,
    srv,
    cli_link_li,
    srv_link_li,
  };

  let payload = make_payload(4 * 1024 * 1024, 0x2026_1710);
  let elapsed = run_pair_transfer(
    &world,
    &mut pair,
    &payload,
    Duration::from_secs(40),
    usize::MAX,
    |_, _, _| {},
  )?;
  let delivered_li: Vec<u64> = (0..pair.cli.path_cnt())
    .map(|id| pair.cli.path_delivered(id))
    .collect();
  let drop_mtu = world.node_stat(n_a).drop_mtu;
  eprintln!(
    "[sim] heterogeneous_public_wan_overlay_1280_multipath: elapsed={elapsed:?} delivered={delivered_li:?} drop_mtu={drop_mtu}"
  );
  assert!(
    delivered_li.iter().filter(|&&byte| byte > 0).count() >= 3,
    "aggregation used too few paths: {delivered_li:?}"
  );
  assert!(
    delivered_li[2] > 0 && delivered_li[3] > 0,
    "1280-byte overlay paths carried no data: {delivered_li:?}"
  );
  assert_eq!(drop_mtu, 0, "session emitted datagrams above the 1280 MTU");
  OK
}
