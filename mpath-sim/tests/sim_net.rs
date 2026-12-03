use std::{
  cell::{Cell, RefCell},
  future::Future,
  net::{IpAddr, Ipv4Addr, SocketAddr},
  pin::pin,
  ptr,
  task::{Context, Poll, RawWaker, RawWakerVTable, Waker},
  time::{Duration, Instant},
};

use aok::{OK, Void};
use fastrand::Rng;
use mpath_link::{AsyncLink, LinkAddr, LinkKind};
use mpath_nat::NatType;
use mpath_punch::{Error as PunchError, PunchHost};
use mpath_sim::{LinkProfile, PcapWriter, SimClock, SimNat, SimWorld, run_pair};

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

#[test]
fn nat_edge_port_ranges_and_rebind_safe() -> Void {
  let mut rng = Rng::with_seed(99);
  let dst: SocketAddr = "203.0.113.10:9000".parse()?;

  // Inverted bounds normalize safely without panicking in `rebind`.
  let mut dec = SimNat::new(NatType::SymmetricEasyDec, Ipv4Addr::new(198, 51, 100, 5))
    .with_port_range(50200, 50000);
  let ext1 = dec.on_outbound(1000, false, dst, &mut rng);
  assert!((50000..=50200).contains(&ext1.port()));
  dec.rebind(Ipv4Addr::new(198, 51, 100, 6));
  let ext2 = dec.on_outbound(1000, false, dst, &mut rng);
  assert_eq!(ext2.port(), 50200);

  // Single-port range must never exceed `port_max`.
  let mut single =
    SimNat::new(NatType::Symmetric, Ipv4Addr::new(198, 51, 100, 7)).with_port_range(40500, 40500);
  let ext_single = single.on_outbound(2000, false, dst, &mut rng);
  assert_eq!(ext_single.port(), 40500);
  OK
}

#[test]
fn clock_overflow_oob_node_and_tcp_timeout_safe() -> Void {
  let base = Instant::now();
  let mut clock = SimClock::new(base);
  clock.advance_by(Duration::MAX);
  assert!(clock.now() >= base);

  let world = SimWorld::new(11);
  assert_eq!(world.node_stat(99).tx_pkt, 0);
  world.rebind_nat(99, Ipv4Addr::new(192, 0, 2, 1));
  assert_eq!(
    world.node_pub_addr(99, LinkKind::UdpV4, 1234).port_hint,
    1234
  );

  let n_a = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 10),
    LinkProfile::default(),
  );
  let host_a = world.host(n_a);
  let local = LinkAddr::from_tcp_addr("198.51.100.10:41234".parse()?);
  let remote = LinkAddr::from_tcp_addr("198.51.100.20:41235".parse()?);
  let (res, _) = run_pair(
    &world,
    host_a.tcp_sim_open(&local, &remote, Duration::from_millis(20)),
    async { OK },
    Duration::from_secs(1),
  )?;
  assert!(matches!(res, Err(PunchError::Timeout)));
  // After timeout, the stale local port must be reusable cleanly.
  let rebound = world.bind_socket(n_a, true, 41234)?;
  assert_eq!(rebound.meta().local.port_hint, 41234);
  assert!(rebound.meta().local.is_v4_mapped());
  assert!(
    world
      .node_pub_addr(n_a, LinkKind::UdpV4, 41234)
      .is_v4_mapped()
  );

  // `advance_by` must drop its `RefCell` borrow before invoking wakers.
  thread_local! {
    static WAKE_STATE: (RefCell<Option<SimWorld>>, Cell<bool>) = const { (RefCell::new(None), Cell::new(false)) };
  }
  fn wake_fn(_: *const ()) {
    WAKE_STATE.with(|(slot, woken)| {
      if let Some(w) = slot.borrow().as_ref() {
        let _ = w.elapsed();
      }
      woken.set(true);
    });
  }
  fn clone_fn(p: *const ()) -> RawWaker {
    RawWaker::new(p, &VTABLE)
  }
  fn noop_fn(_: *const ()) {}
  static VTABLE: RawWakerVTable = RawWakerVTable::new(clone_fn, wake_fn, wake_fn, noop_fn);

  WAKE_STATE.with(|(slot, woken)| {
    *slot.borrow_mut() = Some(world.clone());
    woken.set(false);
  });
  // SAFETY: `VTABLE` operates purely on thread-local state and a null data pointer.
  let waker = unsafe { Waker::from_raw(RawWaker::new(ptr::null(), &VTABLE)) };
  let mut cx = Context::from_waker(&waker);
  let mut sleeper = pin!(host_a.sleep(Duration::from_millis(5)));
  assert!(matches!(sleeper.as_mut().poll(&mut cx), Poll::Pending));
  world.advance_by(Duration::from_millis(10));
  let woken = WAKE_STATE.with(|(slot, woken)| {
    *slot.borrow_mut() = None;
    woken.get()
  });
  assert!(woken);
  assert!(matches!(sleeper.as_mut().poll(&mut cx), Poll::Ready(())));
  OK
}
