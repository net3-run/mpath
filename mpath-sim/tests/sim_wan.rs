use std::{net::Ipv4Addr, time::Duration};

use aok::{OK, Void};
use mpath_link::{ECN_CE, ECN_ECT0, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimLink, SimWorld};

const IP_A: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 201);
const IP_B: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 202);

fn node_pair(world: &SimWorld, profile: LinkProfile) -> (usize, usize) {
  let n_a = world.add_node(NatType::OpenInternet, IP_A, profile);
  let n_b = world.add_node(NatType::OpenInternet, IP_B, profile);
  (n_a, n_b)
}

fn drain(world: &SimWorld, link: &SimLink) -> Vec<Vec<u8>> {
  let mut out = Vec::new();
  while let Some((_, data)) = world.try_recv(link) {
    out.push(data.to_vec());
  }
  out
}

fn drain_meta(world: &SimWorld, link: &SimLink) -> Vec<u8> {
  let mut out = Vec::new();
  while let Some((_, _, ecn)) = world.try_recv_meta(link) {
    out.push(ecn);
  }
  out
}

fn flush(world: &SimWorld, link: &SimLink) -> Vec<Vec<u8>> {
  while world.step(1_000_000) {}
  drain(world, link)
}

fn seq_u16(payload: &[u8]) -> u16 {
  u16::from_be_bytes([payload[0], payload[1]])
}

/// Gilbert-Elliott burst loss must latch into long contiguous drop runs once
/// the channel enters the bad state.
#[test]
fn ge_burst_loss_latches_contiguous_tail() -> Void {
  let world = SimWorld::new(0x0020_2701);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(2),
    ge_enter_ppm: 10_000,
    ge_stay_ppm: 1_000_000,
    ..Default::default()
  };
  let (n_a, n_b) = node_pair(&world, profile);
  let link_a = world.bind_socket(n_a, false, 52000)?;
  let link_b = world.bind_socket(n_b, false, 52001)?;
  let dst = world.node_pub_addr(n_b, LinkKind::UdpV4, 52001);

  for seq in 0..600u16 {
    world.send_via(&link_a, &dst, &seq.to_be_bytes())?;
    world.advance_by(Duration::from_micros(500));
  }
  let got: Vec<u16> = flush(&world, &link_b).iter().map(|p| seq_u16(p)).collect();
  let drop_random = world.node_stat(n_a).drop_random;

  assert!(!got.is_empty(), "GE channel dropped every probe");
  assert_eq!(
    got,
    (0..got.len() as u16).collect::<Vec<_>>(),
    "GE burst must drop only a contiguous tail"
  );
  assert!(got.len() < 600, "GE burst never latched: {got:?}");
  assert_eq!(drop_random, 600 - got.len() as u64);
  OK
}

/// Explicit reordering must scramble arrival order while preserving the packet multiset.
#[test]
fn reorder_delays_rearrive_out_of_order() -> Void {
  let world = SimWorld::new(0x0020_2702);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(3),
    reorder_ppm: 500_000,
    reorder_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let (n_a, n_b) = node_pair(&world, profile);
  let link_a = world.bind_socket(n_a, false, 52100)?;
  let link_b = world.bind_socket(n_b, false, 52101)?;
  let dst = world.node_pub_addr(n_b, LinkKind::UdpV4, 52101);

  for seq in 0..64u16 {
    world.send_via(&link_a, &dst, &seq.to_be_bytes())?;
  }
  let got: Vec<u16> = flush(&world, &link_b).iter().map(|p| seq_u16(p)).collect();
  let mut sorted = got.clone();
  sorted.sort_unstable();

  assert_eq!(sorted, (0..64u16).collect::<Vec<_>>());
  assert!(world.node_stat(n_a).reorder_pkt > 0);
  assert_ne!(got, sorted, "reorder model preserved original order");
  OK
}

/// trTCM burst policing must pass the peak burst then hard-limit, and an
/// in-flight rate step-up must immediately restore throughput.
#[test]
fn trtcm_burst_limit_and_bandwidth_step_up() -> Void {
  let world = SimWorld::new(0x0020_2703);
  let slow = LinkProfile {
    prop_delay: Duration::from_millis(1),
    policer_bps: 500_000,
    policer_burst_byte: 1_000,
    policer_peak_bps: 2_000_000,
    policer_peak_burst_byte: 2_000,
    policer_ecn: true,
    ..Default::default()
  };
  let (n_a, n_b) = node_pair(&world, slow);
  let link_a = world.bind_socket(n_a, false, 52200)?;
  let link_b = world.bind_socket(n_b, false, 52201)?;
  let dst = world.node_pub_addr(n_b, LinkKind::UdpV4, 52201);

  // Unpaced burst: peak bucket admits 2 KiB, committed bucket marks the yellow
  // packet, then every further packet is red-dropped.
  for _ in 0..10 {
    world.send_via(&link_a, &dst, &[7u8; 1_000])?;
  }
  let burst_stat = world.node_stat(n_a);
  assert_eq!(burst_stat.mark_ecn, 1, "yellow class not ECN-marked");
  assert_eq!(burst_stat.drop_policer, 8, "peak bucket did not hard-limit");
  let _ = flush(&world, &link_b);

  // Step up to 4 MB/s committed and pace 1 KiB/ms: the committed bucket refills
  // exactly as fast as traffic arrives, so no new policer drops appear.
  world.advance_by(Duration::from_secs(1));
  world.set_socket_profile(
    &link_a,
    LinkProfile {
      prop_delay: Duration::from_millis(1),
      policer_bps: 4_000_000,
      policer_burst_byte: 4_000,
      policer_peak_bps: 10_000_000,
      policer_peak_burst_byte: 4_000,
      policer_ecn: true,
      ..Default::default()
    },
  );
  let drop_before = world.node_stat(n_a).drop_policer;
  for _ in 0..100 {
    world.send_via(&link_a, &dst, &[9u8; 1_000])?;
    world.advance_by(Duration::from_millis(1));
  }
  let drop_after = world.node_stat(n_a).drop_policer;
  assert_eq!(
    drop_after, drop_before,
    "policer still dropping after bandwidth step-up"
  );
  OK
}

fn run_codel(codel_ecn: bool) -> aok::Result<(u64, u64, usize)> {
  let world = SimWorld::new(if codel_ecn { 0x0020_2704 } else { 0x0020_2705 });
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(1),
    bw_bps: 1_000_000,
    queue_byte_cap: 4_000_000,
    codel_target: Duration::from_millis(20),
    codel_interval: Duration::from_millis(10),
    codel_ecn,
    ..Default::default()
  };
  let (n_a, n_b) = node_pair(&world, profile);
  let link_a = world.bind_socket(n_a, false, 52300)?;
  let link_b = world.bind_socket(n_b, false, 52301)?;
  let dst = world.node_pub_addr(n_b, LinkKind::UdpV4, 52301);
  for _ in 0..400 {
    world.send_via(&link_a, &dst, &[3u8; 1_000])?;
    world.advance_by(Duration::from_micros(500));
  }
  let delivered = flush(&world, &link_b).len();
  let stat = world.node_stat(n_a);
  Ok((stat.mark_ecn, stat.drop_codel, delivered))
}

/// CoDel must keep sojourn bounded by ECN-marking or dropping once the
/// serialization queue exceeds the target.
#[test]
fn codel_bounds_sojourn_with_ecn_and_drop() -> Void {
  let (mark_ecn, drop_codel, delivered_ecn) = run_codel(true)?;
  assert!(mark_ecn > 0, "CoDel never ECN-marked a CE packet");
  assert_eq!(drop_codel, 0, "ECN CoDel mode dropped packets");
  assert!(delivered_ecn > 0);

  let (_, drop_codel, delivered_drop) = run_codel(false)?;
  assert!(drop_codel > 0, "CoDel drop mode never dropped");
  assert!(delivered_drop < delivered_ecn);
  OK
}

/// CoDel's control law must speed up as the drop count grows: a sustained
/// overload produces more than one fixed-interval drop inside three intervals.
#[test]
fn codel_interval_shrinks_with_drop_count() -> Void {
  let world = SimWorld::new(0x0020_2707);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(1),
    bw_bps: 100_000,
    codel_target: Duration::from_millis(5),
    codel_interval: Duration::from_millis(100),
    codel_ecn: true,
    ..Default::default()
  };
  let (n_a, n_b) = node_pair(&world, profile);
  let link_a = world.bind_socket(n_a, false, 52500)?;
  let link_b = world.bind_socket(n_b, false, 52501)?;
  let dst = world.node_pub_addr(n_b, LinkKind::UdpV4, 52501);
  // Two seconds of sustained overload: a fixed `interval` cadence would mark
  // ten times, while RFC 8289 `interval / sqrt(count)` marks far more often.
  for _ in 0..2_000 {
    world.send_via(&link_a, &dst, &[5u8; 1_000])?;
    world.advance_by(Duration::from_millis(1));
  }
  let stat = world.node_stat(n_a);
  assert_eq!(stat.drop_codel, 0, "ECN CoDel dropped a packet");
  assert!(
    stat.mark_ecn >= 24,
    "CoDel interval never accelerated: {} marks",
    stat.mark_ecn
  );
  let _ = flush(&world, &link_b);
  OK
}

/// CoDel CE marks and base ECT(0) codepoints must survive the in-flight heap,
/// socket inbox, and `try_recv_meta` delivery path.
#[test]
fn codel_ecn_crosses_sim_delivery_metadata() -> Void {
  let world = SimWorld::new(0x0020_2708);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(1),
    bw_bps: 100_000,
    codel_target: Duration::from_millis(5),
    codel_interval: Duration::from_millis(20),
    codel_ecn: true,
    ..Default::default()
  };
  let (n_a, n_b) = node_pair(&world, profile);
  let link_a = world.bind_socket(n_a, false, 52600)?;
  let link_b = world.bind_socket(n_b, false, 52601)?;
  let dst = world.node_pub_addr(n_b, LinkKind::UdpV4, 52601);
  for _ in 0..80 {
    world.send_via(&link_a, &dst, &[7u8; 1_000])?;
    world.advance_by(Duration::from_millis(1));
  }
  while world.step(1_000_000) {}
  let ecn_li = drain_meta(&world, &link_b);
  let stat = world.node_stat(n_a);
  assert!(!ecn_li.is_empty());
  assert!(
    ecn_li.contains(&ECN_ECT0),
    "no packet kept its ECT(0) codepoint"
  );
  assert!(
    ecn_li.contains(&ECN_CE),
    "CoDel CE never reached the receiver metadata"
  );
  assert_eq!(
    ecn_li.iter().filter(|&&ecn| ecn == ECN_CE).count() as u64,
    stat.mark_ecn
  );
  OK
}

/// Asymmetric profiles must drop only on the lossy reverse direction.
#[test]
fn asymmetric_reverse_loss_only() -> Void {
  let world = SimWorld::new(0x0020_2705);
  let clean = LinkProfile {
    prop_delay: Duration::from_millis(2),
    ..Default::default()
  };
  let lossy = LinkProfile {
    prop_delay: Duration::from_millis(2),
    loss_ppm: 200_000,
    ..Default::default()
  };
  let n_a = world.add_node(NatType::OpenInternet, IP_A, clean);
  let n_b = world.add_node(NatType::OpenInternet, IP_B, lossy);
  let link_a = world.bind_socket(n_a, false, 52400)?;
  let link_b = world.bind_socket(n_b, false, 52401)?;
  world.set_socket_profile(&link_a, clean);
  world.set_socket_profile(&link_b, lossy);
  let dst_b = world.node_pub_addr(n_b, LinkKind::UdpV4, 52401);
  let dst_a = world.node_pub_addr(n_a, LinkKind::UdpV4, 52400);

  for seq in 0..200u16 {
    world.send_via(&link_a, &dst_b, &seq.to_be_bytes())?;
  }
  let forward = flush(&world, &link_b).len();
  for seq in 0..200u16 {
    world.send_via(&link_b, &dst_a, &seq.to_be_bytes())?;
  }
  let reverse = flush(&world, &link_a).len();

  assert_eq!(forward, 200, "clean forward direction lost packets");
  assert!(reverse < 200, "lossy reverse direction dropped nothing");
  assert_eq!(world.node_stat(n_a).drop_random, 0);
  assert!(world.node_stat(n_b).drop_random > 0);
  OK
}

/// A deep 500 ms DropTail queue must inflate probe sojourn without dropping.
#[test]
fn deep_bufferbloat_delays_probe() -> Void {
  let world = SimWorld::new(0x0020_2706);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(5),
    bw_bps: 1_000_000,
    queue_byte_cap: 2_000_000,
    ..Default::default()
  };
  let (n_a, n_b) = node_pair(&world, profile);
  let link_a = world.bind_socket(n_a, false, 52500)?;
  let link_b = world.bind_socket(n_b, false, 52501)?;
  let dst = world.node_pub_addr(n_b, LinkKind::UdpV4, 52501);

  for _ in 0..500 {
    world.send_via(&link_a, &dst, &[1u8; 1_000])?;
  }
  world.send_via(&link_a, &dst, b"probe")?;

  let mut probe_at = None;
  while world.step(1_000_000) {
    while let Some((_, data)) = world.try_recv(&link_b) {
      if data.as_ref() == b"probe" {
        probe_at = Some(world.elapsed());
      }
    }
  }
  let sojourn = probe_at.expect("probe never delivered");
  assert!(
    sojourn >= Duration::from_millis(450),
    "bufferbloat queue drained too fast: {sojourn:?}"
  );
  assert_eq!(world.node_stat(n_a).drop_queue, 0);
  OK
}

/// A 1280-byte PMTUD blackhole must silently drop larger datagrams and pass
/// everything at or below the limit.
#[test]
fn pmtud_1280_blackhole_drops_oversize() -> Void {
  let world = SimWorld::new(0x0020_2707);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(2),
    mtu: 1280,
    ..Default::default()
  };
  let (n_a, n_b) = node_pair(&world, profile);
  let link_a = world.bind_socket(n_a, false, 52600)?;
  let link_b = world.bind_socket(n_b, false, 52601)?;
  let dst = world.node_pub_addr(n_b, LinkKind::UdpV4, 52601);

  world.send_via(&link_a, &dst, &[5u8; 1_400])?;
  world.send_via(&link_a, &dst, &[5u8; 1_281])?;
  assert!(flush(&world, &link_b).is_empty());
  assert_eq!(world.node_stat(n_a).drop_mtu, 2);

  world.send_via(&link_a, &dst, &[5u8; 1_280])?;
  world.send_via(&link_a, &dst, &[5u8; 1_200])?;
  let got = flush(&world, &link_b);
  assert_eq!(got.len(), 2, "MTU-sized datagrams were blackholed");
  assert_eq!(world.node_stat(n_a).drop_mtu, 2);
  OK
}

/// CoDel drop mode must update `codel_count` / `codel_drop_next_us` and skip
/// advancing serialization time for dropped packets.
#[test]
fn codel_drop_mode_paces_by_interval_and_relieves_queue() -> Void {
  let world = SimWorld::new(0x0020_2709);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(1),
    bw_bps: 100_000,
    codel_target: Duration::from_millis(5),
    codel_interval: Duration::from_millis(100),
    codel_ecn: false,
    ..Default::default()
  };
  let (n_a, n_b) = node_pair(&world, profile);
  let link_a = world.bind_socket(n_a, false, 52700)?;
  let link_b = world.bind_socket(n_b, false, 52701)?;
  let dst = world.node_pub_addr(n_b, LinkKind::UdpV4, 52701);

  // 200 packets of 1000B over 200ms (1 MB/s arrival vs 100 KB/s bottleneck).
  // `codel_interval` is 100ms, so drop mode drops only a handful of packets
  // rather than every packet once `first_above` expires.
  for _ in 0..200 {
    world.send_via(&link_a, &dst, &[9u8; 1_000])?;
    world.advance_by(Duration::from_millis(1));
  }
  let stat = world.node_stat(n_a);
  let delivered = flush(&world, &link_b).len();
  assert!(stat.drop_codel >= 1, "CoDel drop mode never dropped");
  assert!(
    stat.drop_codel < 20,
    "CoDel drop mode dropped too aggressively without interval pacing: {}",
    stat.drop_codel
  );
  assert_eq!(delivered as u64 + stat.drop_codel, 200);
  OK
}
