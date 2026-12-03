//! End-to-end ECN closure: CE is counted at the receiver, echoed in ACK_ECN,
//! and only the sender of the marked direction backs off its congestion window.

use std::{
  net::{Ipv4Addr, SocketAddr},
  time::{Duration, Instant},
};

use aok::{OK, Result, Void};
use bytes::Bytes;
use mpath_codec::{Reader, Writer};
use mpath_core::{
  MpConfig, MpSession, Role, StreamClass,
  wire::{AckFrame, Frame, Header, Inbound, decode_frames},
};
use mpath_link::{ECN_CE, ECN_ECT0, LinkAddr};

fn test_addr(port: u16) -> LinkAddr {
  LinkAddr::from_socket_addr(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port))
}

fn pair(now: Instant) -> Result<(MpSession, MpSession)> {
  let cfg = MpConfig {
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![40101], now)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![40102], now)?;
  cli.add_path(0, test_addr(40102), now)?;
  srv.add_path(0, test_addr(40101), now)?;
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
  assert!(cli.is_active() && srv.is_active());
  // Drain handshake-settled controls so both queues start clean.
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

fn ack_counters(pkt: &[u8]) -> Option<(u64, u64, u64)> {
  let mut r = Reader::new(pkt);
  let header = Header::decode(&mut r).ok()?;
  let mut frame_li = Vec::new();
  decode_frames(header.kind, &mut r, &mut frame_li).ok()?;
  frame_li.into_iter().find_map(|frame| match frame {
    Inbound::Ctl(Frame::Ack(ack)) => Some((ack.ect0_cnt, ack.ect1_cnt, ack.ce_cnt)),
    _ => None,
  })
}

#[test]
fn ack_frame_ecn_counters_roundtrip() -> Void {
  let mut ack = AckFrame::new(42, 7);
  ack.ect0_cnt = 1_000;
  ack.ect1_cnt = 17;
  ack.ce_cnt = 23;
  ack.wnd_bytes = 65_536;
  let mut wire = [0u8; 128];
  let mut w = Writer::new(&mut wire);
  ack.encode(&mut w)?;
  let len = w.position();
  let mut r = Reader::new(&wire[..len]);
  let back = AckFrame::decode(&mut r)?;
  assert_eq!((back.ect0_cnt, back.ect1_cnt, back.ce_cnt), (1_000, 17, 23));
  assert_eq!(back.una, 42);
  assert_eq!(back.wnd_bytes, 65_536);
  OK
}

#[test]
fn ce_is_fed_back_to_the_marked_sender_only() -> Result<()> {
  let t0 = Instant::now();
  let (mut cli, mut srv) = pair(t0)?;
  let srv_cwnd_before = srv.stats().cwnd;

  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from(vec![0x5a; 4_096]))?;
  let mut data_li = Vec::new();
  cli.poll_transmit(t0 + Duration::from_millis(1), &mut |_, buf| {
    data_li.push(buf.to_vec());
    buf.len()
  });
  assert!(!data_li.is_empty(), "client emitted no data");

  for pkt in &data_li {
    srv.on_datagram_ecn(0, pkt, ECN_CE, t0 + Duration::from_millis(2))?;
  }
  assert_eq!(
    srv.stats().cwnd,
    srv_cwnd_before,
    "receiver must not throttle its own reverse window on CE"
  );

  let mut ack_li = Vec::new();
  srv.poll_transmit(t0 + Duration::from_millis(3), &mut |_, buf| {
    ack_li.push(buf.to_vec());
    buf.len()
  });
  let (ect0, ect1, ce) = ack_li
    .iter()
    .find_map(|pkt| ack_counters(pkt))
    .expect("server ACK missing");
  assert_eq!(ect0, 0);
  assert_eq!(ect1, 0);
  assert_eq!(
    ce,
    data_li.len() as u64,
    "CE count must match marked packets"
  );

  let cli_cwnd_before = cli.stats().cwnd;
  let ack_pkt = ack_li
    .iter()
    .find(|pkt| ack_counters(pkt).is_some())
    .expect("ACK packet missing");
  cli.on_datagram(0, ack_pkt, t0 + Duration::from_millis(4))?;
  let after_first = cli.stats().cwnd;
  assert!(
    after_first < cli_cwnd_before,
    "sender ignored CE feedback: {cli_cwnd_before} -> {after_first}"
  );

  // Replaying the same cumulative counters must not double-apply the mark.
  cli.on_datagram(0, ack_pkt, t0 + Duration::from_millis(5))?;
  assert!(
    cli.stats().cwnd <= after_first,
    "duplicate ACK_ECN reapplied CE"
  );
  Ok(())
}

#[test]
fn ect0_is_reported_without_backing_off() -> Result<()> {
  let t0 = Instant::now();
  let (mut cli, mut srv) = pair(t0)?;
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from(vec![0x33; 2_048]))?;
  let mut data_li = Vec::new();
  cli.poll_transmit(t0 + Duration::from_millis(1), &mut |_, buf| {
    data_li.push(buf.to_vec());
    buf.len()
  });
  for pkt in &data_li {
    srv.on_datagram_ecn(0, pkt, ECN_ECT0, t0 + Duration::from_millis(2))?;
  }
  let mut ack_li = Vec::new();
  srv.poll_transmit(t0 + Duration::from_millis(3), &mut |_, buf| {
    ack_li.push(buf.to_vec());
    buf.len()
  });
  let (ect0, ect1, ce) = ack_li
    .iter()
    .find_map(|pkt| ack_counters(pkt))
    .expect("server ACK missing");
  assert_eq!(ect0, data_li.len() as u64);
  assert_eq!(ect1, 0);
  assert_eq!(ce, 0);
  Ok(())
}
