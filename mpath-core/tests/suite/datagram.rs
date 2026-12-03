use std::{
  net::{Ipv4Addr, SocketAddr},
  time::{Duration, Instant},
};

use aok::{OK, Result};
use bytes::Bytes;
use mpath_core::{
  MTU_BASE, MTU_MIN, MpConfig, MpSession, Role,
  wire::{DGRAM_FRAME_OVERHEAD, HEADER_LEN},
};
use mpath_link::LinkAddr;

fn handshake_pair(
  cfg_cli: MpConfig,
  cfg_srv: MpConfig,
  now: Instant,
) -> Result<(MpSession, MpSession)> {
  let cli_addr = LinkAddr::from_socket_addr(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 40001));
  let srv_addr = LinkAddr::from_socket_addr(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 40002));
  let mut cli = MpSession::new(Role::Client, cfg_cli, vec![40001], now)?;
  let mut srv = MpSession::new(Role::Server, cfg_srv, vec![40002], now)?;
  cli.add_path(0, srv_addr, now)?;
  srv.add_path(0, cli_addr, now)?;

  let mut pkt_li = Vec::new();
  cli.poll_transmit(now, &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    srv.on_datagram(0, &pkt, now)?;
  }
  srv.poll_transmit(now, &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    cli.on_datagram(0, &pkt, now)?;
  }
  assert!(cli.is_active());
  assert!(srv.is_active());

  // Flush initial ServerHello ACK and any handshake-settled control frames so queues start clean.
  cli.poll_transmit(now, &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    srv.on_datagram(0, &pkt, now)?;
  }
  srv.poll_transmit(now, &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    cli.on_datagram(0, &pkt, now)?;
  }
  Ok((cli, srv))
}

#[test]
fn datagram_unreliable_skip_and_idle_zero() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    idle_timeout: Duration::ZERO,
    // Keepalive (session level and per lane) legitimately schedules a wake of its own, so it is
    // pushed far out to isolate the idle behaviour (`ZERO` would mean "always due").
    keepalive: Duration::from_secs(3600),
    mtu_max: mpath_core::MTU_BASE,
    ..Default::default()
  };
  let (mut cli, mut srv) = handshake_pair(cfg.clone(), cfg, start)?;

  // idle_timeout = ZERO never schedules an idle timer; nothing else is due right after handshake.
  assert!(
    cli
      .next_timer(start)
      .is_none_or(|t| t >= start + Duration::from_secs(60)),
    "unexpected immediate timer: {:?}",
    cli
      .next_timer(start)
      .map(|t| t.saturating_duration_since(start))
  );
  assert_eq!(cli.last_recv_at(), start);

  // Also verify nonzero idle_timeout schedules at last_recv + idle_timeout.
  // Keepalive is pushed out again so the idle timer is the earliest deadline.
  let idle_cfg = MpConfig {
    idle_timeout: Duration::from_secs(30),
    keepalive: Duration::from_secs(3600),
    mtu_max: mpath_core::MTU_BASE,
    ..Default::default()
  };
  let (cli_idle, _) = handshake_pair(idle_cfg.clone(), idle_cfg, start)?;
  assert_eq!(
    cli_idle.next_timer(start),
    Some(start + Duration::from_secs(30))
  );

  // Send 3 datagrams; drop packet #1 to verify no retransmission and no HoL block.
  cli.queue_datagram(Bytes::from_static(b"msg-0"))?;
  cli.queue_datagram(Bytes::from_static(b"msg-1-drop"))?;
  cli.queue_datagram(Bytes::from_static(b"msg-2"))?;

  let mut wire_li = Vec::new();
  cli.poll_transmit(start, &mut |_, buf| {
    wire_li.push(buf.to_vec());
    buf.len()
  });
  assert_eq!(wire_li.len(), 3);

  // Deliver #0 and #2, drop #1.
  srv.on_datagram(0, &wire_li[0], start + Duration::from_millis(5))?;
  srv.on_datagram(0, &wire_li[2], start + Duration::from_millis(6))?;
  assert_eq!(srv.poll_datagram().as_deref(), Some(b"msg-0".as_slice()));
  assert_eq!(srv.poll_datagram().as_deref(), Some(b"msg-2".as_slice()));
  assert!(srv.poll_datagram().is_none());

  // Pump PTO on client so lost #1 turns into SkipSeq instead of retransmission.
  let later = start + Duration::from_secs(4);
  let mut after_pto = Vec::new();
  cli.poll_transmit(later, &mut |_, buf| {
    after_pto.push(buf.to_vec());
    buf.len()
  });
  for pkt in &after_pto {
    srv.on_datagram(0, pkt, later)?;
  }
  // Lost datagram #1 must never reappear on server.
  assert!(srv.poll_datagram().is_none());
  assert_eq!(srv.last_recv_at(), later);
  OK
}

#[test]
fn datagram_queue_drops_oldest_when_full() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    mtu_max: mpath_core::MTU_BASE,
    ..Default::default()
  };
  let (mut cli, _) = handshake_pair(cfg.clone(), cfg, start)?;
  for i in 0..80u32 {
    cli.queue_datagram(Bytes::from(format!("f-{i}")))?;
  }
  let mut cnt = 0usize;
  let mut first = Vec::new();
  cli.poll_transmit(start, &mut |_, buf| {
    if cnt == 0 {
      first = buf.to_vec();
    }
    cnt += 1;
    buf.len()
  });
  assert_eq!(cnt, 64);
  assert!(first.ends_with(b"f-16"));
  OK
}

/// Standby lanes go silent while the session keepalive only pings the best path, so their NAT
/// bindings expire; the per-lane keepalive has to schedule a wake and then actually emit.
#[test]
fn lane_keepalive_schedules_and_emits() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    keepalive: Duration::from_secs(1),
    idle_timeout: Duration::ZERO,
    mtu_max: mpath_core::MTU_BASE,
    ..Default::default()
  };
  let (mut cli, _srv) = handshake_pair(cfg.clone(), cfg, start)?;

  let due = cli
    .next_timer(start)
    .expect("keepalive must schedule a wake");
  assert!(
    due <= start + Duration::from_secs(1),
    "keepalive wake is too late: {:?}",
    due.saturating_duration_since(start)
  );

  let mut pkt_cnt = 0usize;
  cli.poll_transmit(start + Duration::from_millis(1100), &mut |_, buf| {
    pkt_cnt += 1;
    buf.len()
  });
  assert!(pkt_cnt > 0, "keepalive deadline must emit a ping");
  OK
}

/// A queued control frame on an anti-amplification-blocked path cannot leave until an
/// inbound packet grows the 3x allowance, so `next_timer` must not return `now`.
#[test]
fn blocked_control_queue_does_not_spin_next_timer() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    mtu_max: mpath_core::MTU_BASE,
    ..Default::default()
  };
  let peer = LinkAddr::from_socket_addr(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 40004));
  let mut srv = MpSession::new(Role::Server, cfg, vec![40003], start)?;
  srv.add_path(0, peer, start)?;
  // Nothing has been received yet, so `tx_unverified + len <= 3 * rx_unverified` is false
  // for every non-empty control packet.
  srv.announce_observed_addr(0, peer);
  assert_ne!(
    srv.next_timer(start),
    Some(start),
    "queued control frame busy-spins next_timer"
  );
  OK
}

/// A datagram stuck behind a full congestion window has no timer-driven release: only an
/// ACK can reopen the window, so `next_timer` must not return `now`.
#[test]
fn window_blocked_datagram_does_not_spin_next_timer() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    mtu_max: mpath_core::MTU_BASE,
    ..Default::default()
  };
  let (mut cli, _srv) = handshake_pair(cfg.clone(), cfg, start)?;
  for _ in 0..40 {
    cli.queue_datagram(Bytes::from(vec![0u8; 1_200]))?;
  }
  let mut sent = 0usize;
  cli.poll_transmit(start, &mut |_, buf| {
    sent += 1;
    buf.len()
  });
  assert!(sent < 40, "the congestion window must block the queue tail");
  assert_ne!(
    cli.next_timer(start),
    Some(start),
    "window-blocked datagram busy-spins next_timer"
  );
  OK
}

#[test]
fn peer_caps_and_payload_bounds() -> Result<()> {
  let start = Instant::now();
  let default_cfg = MpConfig::default();
  let cli = MpSession::new(Role::Client, default_cfg.clone(), vec![40001], start)?;

  // Fresh session has no peer-advertised capabilities.
  assert_eq!(
    cli.peer_caps(),
    0,
    "peer_caps() must be zero before handshake"
  );

  let default_overhead = DGRAM_FRAME_OVERHEAD + HEADER_LEN;
  assert!(
    cli.max_datagram_payload() > 0,
    "max_datagram_payload() must be positive with default config"
  );
  assert_eq!(
    cli.max_datagram_payload(),
    usize::from(MTU_BASE).saturating_sub(default_overhead),
    "fallback payload must be base MTU minus datagram frame overhead"
  );

  // Smallest usable MTU keeps the payload within the minimum datagram budget.
  let small_cfg = MpConfig {
    mtu_base: MTU_MIN,
    mtu_max: MTU_MIN,
    ..Default::default()
  };
  let small = MpSession::new(Role::Client, small_cfg, vec![40002], start)?;
  assert!(
    small.max_datagram_payload() <= usize::from(MTU_MIN).saturating_sub(default_overhead),
    "small-MTU payload must fit inside MTU_MIN"
  );
  assert_eq!(small.peer_caps(), 0);
  OK
}
