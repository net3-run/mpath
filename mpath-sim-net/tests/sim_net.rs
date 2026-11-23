use std::{
  net::{IpAddr, Ipv4Addr, SocketAddr},
  time::Duration,
};

use aok::{OK, Void};
use fastrand::Rng;
use mpath_link::LinkKind;
use mpath_nat::NatType;
use mpath_sim_net::{LinkProfile, PcapWriter, SimNat, SimWorld};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

#[test]
fn sim_nat_filtering_policer_and_pcap_work() -> Void {
  let mut rng = Rng::with_seed(42);
  let mut restricted = SimNat::new(NatType::Restricted, Ipv4Addr::new(198, 51, 100, 1));
  let stun: SocketAddr = "1.1.1.1:3478".parse()?;
  let peer_ip = Ipv4Addr::new(203, 0, 113, 9);
  let peer_a: SocketAddr = SocketAddr::new(IpAddr::V4(peer_ip), 5000);
  let peer_b: SocketAddr = SocketAddr::new(IpAddr::V4(peer_ip), 5001);
  let stranger: SocketAddr = "203.0.113.99:5000".parse()?;

  let ext = restricted.on_outbound(31000, false, stun, &mut rng);
  // Unknown IP dropped.
  assert_eq!(restricted.on_inbound(false, stranger, ext.port()), None);
  // Sending to `peer_a` whitelists `peer_ip` for `Restricted` Cone NAT.
  let _ = restricted.on_outbound(31000, false, peer_a, &mut rng);
  assert_eq!(
    restricted.on_inbound(false, peer_b, ext.port()),
    Some(31000)
  );

  // PortRestricted rejects `peer_b` even on the same IP until contacted.
  let mut pr = SimNat::new(NatType::PortRestricted, Ipv4Addr::new(198, 51, 100, 2));
  let pr_ext = pr.on_outbound(31000, false, peer_a, &mut rng);
  assert_eq!(pr.on_inbound(false, peer_a, pr_ext.port()), Some(31000));
  assert_eq!(pr.on_inbound(false, peer_b, pr_ext.port()), None);

  // World UDP policer drops excess burst silently while keeping clock monotonic.
  let world = SimWorld::new(7);
  world.enable_pcap();
  let n_a = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(10, 1, 0, 1),
    LinkProfile {
      policer_bps: 10_000,
      policer_burst_byte: 1_500,
      ..Default::default()
    },
  );
  let n_b = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(10, 1, 0, 2),
    LinkProfile::default(),
  );
  let sock_a = world.bind_socket(n_a, false, 4000)?;
  let sock_b = world.bind_socket(n_b, false, 4001)?;
  let dst_b = world.node_pub_addr(n_b, LinkKind::UdpV4, 4001);
  for _ in 0..4 {
    world.send_via(&sock_a, &dst_b, &[7u8; 1_000])?;
  }
  while world.step(5_000) {}
  assert!(world.node_stat(n_a).drop_policer >= 2);
  let _ = sock_b;

  let pcap = world.take_pcap().expect("pcap enabled");
  assert_eq!(&pcap[0..4], &0xA1B2_C3D4u32.to_le_bytes());

  let mut pw = PcapWriter::new(Vec::new())?;
  pw.write_udp(Duration::from_millis(10), peer_a, peer_b, b"probe")?;
  assert_eq!(pw.pkt_cnt(), 1);
  OK
}
