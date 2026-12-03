//! Verifies `LinkCaps::RELIABLE_STREAM` bypasses packet-level PTO/SNACK ARQ
//! and user-space CC throttling.

use std::time::{Duration, Instant};

use aok::{OK, Void};
use bytes::Bytes;
use mpath_cc::CongestionMode;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkAddr, LinkCaps, LinkKind};

fn tcp_addr(port: u16) -> LinkAddr {
  let mut addr = LinkAddr::unspec(LinkKind::TcpV4);
  addr.ip[12..16].copy_from_slice(&[127, 0, 0, 1]);
  addr.port_hint = port;
  addr
}

#[test]
fn reliable_stream_bypasses_pto_and_completes_cleanly() -> Void {
  let mut now = Instant::now();
  let cfg = MpConfig::default();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![51001], now)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![51002], now)?;
  cli.add_path_with_caps(0, tcp_addr(51002), LinkCaps::RELIABLE_STREAM, now)?;
  srv.add_path_with_caps(0, tcp_addr(51001), LinkCaps::RELIABLE_STREAM, now)?;

  // Complete handshake.
  for _ in 0..8 {
    now += Duration::from_millis(5);
    let mut to_srv = Vec::new();
    cli.poll_transmit(now, &mut |_, buf| {
      to_srv.push(buf.to_vec());
      buf.len()
    });
    for pkt in to_srv {
      let _ = srv.on_datagram(0, &pkt, now);
    }
    let mut to_cli = Vec::new();
    srv.poll_transmit(now, &mut |_, buf| {
      to_cli.push(buf.to_vec());
      buf.len()
    });
    for pkt in to_cli {
      let _ = cli.on_datagram(0, &pkt, now);
    }
    if cli.is_active() && srv.is_active() {
      break;
    }
  }
  assert!(cli.is_active() && srv.is_active());

  // Changing CC mode must leave reliable stream path unthrottled without error.
  cli.set_congestion_mode(CongestionMode::Balanced, now);

  let payload: Vec<u8> = (0..(64 * 1024usize)).map(|i| (i % 251) as u8).collect();
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from(payload.clone()))?;
  cli.finish_stream(stream)?;

  let mut in_flight = Vec::new();
  cli.poll_transmit(now, &mut |_, buf| {
    in_flight.push(buf.to_vec());
    buf.len()
  });
  assert!(!in_flight.is_empty());

  // Advance well past PTO before delivering ACKs: a reliable path must NOT enqueue PTO retransmits.
  now += Duration::from_secs(2);
  let mut extra = Vec::new();
  cli.poll_transmit(now, &mut |_, buf| {
    extra.push(buf.to_vec());
    buf.len()
  });
  assert_eq!(cli.stats().retransmit_pkt_cnt, 0);

  for pkt in in_flight.into_iter().chain(extra) {
    let _ = srv.on_datagram(0, &pkt, now);
  }

  let mut out = Vec::with_capacity(payload.len());
  let mut fin = false;
  while let Some(chunk) = srv.poll_chunk() {
    out.extend_from_slice(&chunk.data);
    if chunk.fin {
      fin = true;
    }
  }
  assert!(fin);
  assert_eq!(out, payload);
  assert_eq!(cli.stats().retransmit_pkt_cnt, 0);
  OK
}

#[test]
fn set_congestion_mode_smooth_switches_foreground_and_inherited_paths() -> Void {
  let now = Instant::now();
  let cfg = MpConfig::default();
  let mut sess = MpSession::new(Role::Client, cfg, vec![52001, 52002], now)?;
  let mut udp0 = LinkAddr::unspec(LinkKind::UdpV4);
  udp0.ip[12..16].copy_from_slice(&[198, 51, 100, 1]);
  udp0.port_hint = 53001;
  sess.add_path_with_caps(0, udp0, LinkCaps::NONE, now)?;
  assert_eq!(
    sess.debug_lane_mode(0),
    Some((CongestionMode::Highspeed, CongestionMode::Smooth))
  );

  sess.set_congestion_mode(CongestionMode::Smooth, now);
  assert_eq!(
    sess.debug_lane_mode(0),
    Some((CongestionMode::Smooth, CongestionMode::Smooth))
  );

  // Later expanded UDP paths must inherit the session congestion override.
  let mut udp1 = udp0;
  udp1.port_hint = 53002;
  sess.add_path_with_caps(1, udp1, LinkCaps::NONE, now)?;
  assert_eq!(
    sess.debug_lane_mode(1),
    Some((CongestionMode::Smooth, CongestionMode::Smooth))
  );

  // Reliable stream paths keep Fixed on both lanes.
  sess.add_path_with_caps(2, tcp_addr(53003), LinkCaps::RELIABLE_STREAM, now)?;
  assert_eq!(
    sess.debug_lane_mode(2),
    Some((CongestionMode::Fixed, CongestionMode::Fixed))
  );
  OK
}
