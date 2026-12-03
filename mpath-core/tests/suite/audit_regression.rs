use std::{
  net::{Ipv4Addr, SocketAddr},
  time::{Duration, Instant},
};

use aok::{OK, Result};
use bytes::Bytes;
use mpath_cc::CongestionMode;
use mpath_codec::{Reader, Writer};
use mpath_core::{
  MTU_BASE, MTU_MIN, MpConfig, MpSession, PathState, Role, SessionState, StreamClass,
  fec::{FecDecoder, FecEncoder, FecParityFrame},
  wire::{
    AckFrame, CloseReason, DataFrame, FLAG_FIN, Frame, HEADER_LEN, Header, Hello, HelloAck,
    Inbound, NACK_MAX, PacketKind, SkipSeq, decode_frames, encode_packet,
  },
};
use mpath_link::{LinkAddr, LinkCaps};

fn loopback_addr(port: u16) -> LinkAddr {
  LinkAddr::from_socket_addr(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port))
}

fn handshake_pair(
  cfg_cli: MpConfig,
  cfg_srv: MpConfig,
  now: Instant,
) -> Result<(MpSession, MpSession)> {
  let mut cli = MpSession::new(Role::Client, cfg_cli, vec![41001], now)?;
  let mut srv = MpSession::new(Role::Server, cfg_srv, vec![41002], now)?;
  cli.add_path(0, loopback_addr(41002), now)?;
  srv.add_path(0, loopback_addr(41001), now)?;

  let mut pkt_li = Vec::new();
  for _ in 0..2 {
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
  }
  assert!(cli.is_active());
  assert!(srv.is_active());
  Ok((cli, srv))
}

fn has_packet_kind(buf: &[u8], want: PacketKind) -> bool {
  let mut r = Reader::new(buf);
  let Ok(hdr) = Header::decode(&mut r) else {
    return false;
  };
  hdr.kind == want
}

#[test]
fn lane_keepalive_uses_max_activity_and_does_not_spin() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    keepalive: Duration::from_secs(10),
    idle_timeout: Duration::ZERO,
    ..Default::default()
  };
  let (mut cli, _srv) = handshake_pair(cfg.clone(), cfg, start)?;

  // Jump past one keepalive interval without any RX on path 0: `last_recv_ns`
  // stays near 0, so a `.min()` bug would re-trigger lane keepalive every tick.
  let t1 = start + Duration::from_secs(12);
  let mut ping_cnt = 0usize;
  cli.poll_transmit(t1, &mut |_, buf| {
    if has_packet_kind(buf, PacketKind::Ping) {
      ping_cnt += 1;
    }
    buf.len()
  });
  assert!(
    ping_cnt >= 1,
    "initial idle interval must emit keepalive ping"
  );

  // Immediately afterward (well before the un-ACKed Ping's 1s PTO), `last_lane_activity_ns`
  // must reflect `lane_ka_at_ns` via `.max()` so neither a Ping flood nor an immediate
  // timer spin occurs despite stale `last_recv_ns`.
  for dt_ms in [100, 500] {
    let probe_t = t1 + Duration::from_millis(dt_ms);
    let mut second_ping_cnt = 0usize;
    cli.poll_transmit(probe_t, &mut |_, buf| {
      if has_packet_kind(buf, PacketKind::Ping) {
        second_ping_cnt += 1;
      }
      buf.len()
    });
    assert_eq!(second_ping_cnt, 0, "lane keepalive must not flood pings");
    let wake = cli
      .next_timer(probe_t)
      .expect("keepalive session should stay armed");
    assert!(
      wake > probe_t,
      "next_timer spun immediately at {probe_t:?} instead of waiting"
    );
  }
  OK
}

#[test]
fn flow_control_drop_does_not_ack_rejected_pkt_seq() -> Result<()> {
  let start = Instant::now();
  let cfg_cli = MpConfig {
    mtu_max: MTU_BASE,
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let cfg_srv = MpConfig {
    mtu_max: MTU_BASE,
    recv_wnd_max: 1_500,
    init_wnd: 64 * 1024,
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let (mut cli, mut srv) = handshake_pair(cfg_cli, cfg_srv, start)?;

  let stream = cli.open_stream(StreamClass::Highspeed, true);
  // Queue message 0 and hold its packet back so message 1 stays buffered inside
  // the receiver's reassembly queue (`total_rx_buffered = 900`), filling most of
  // `recv_wnd = 1500`.
  cli.queue_send(stream, Bytes::from(vec![0x11u8; 900]))?;
  let mut pkt_li = Vec::new();
  cli.poll_transmit(start + Duration::from_millis(10), &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  pkt_li.clear();

  // Deliver message 1 out-of-order so `srv` buffers 900 bytes in reassembly.
  cli.queue_send(stream, Bytes::from(vec![0x22u8; 900]))?;
  cli.poll_transmit(start + Duration::from_millis(12), &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    srv.on_datagram(0, &pkt, start + Duration::from_millis(14))?;
  }

  // Drain any ack before sending message 2 so we isolate the rejected packet's seq.
  srv.poll_transmit(start + Duration::from_millis(15), &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  for ack_pkt in pkt_li.drain(..) {
    cli.on_datagram(0, &ack_pkt, start + Duration::from_millis(16))?;
  }

  // Message 2 (`900` B) overflows `recv_wnd = 1500` and is not a head gap filler,
  // so `on_rx_data` must reject it without marking `dropped_seq` in `RecvBitmap`.
  cli.queue_send(stream, Bytes::from(vec![0x33u8; 900]))?;
  cli.poll_transmit(start + Duration::from_millis(20), &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  let mut dropped_seq = None;
  for pkt in pkt_li.drain(..) {
    if has_packet_kind(&pkt, PacketKind::Data) {
      let hdr = Header::decode(&mut Reader::new(&pkt))?;
      dropped_seq = Some(hdr.pkt_seq);
    }
    srv.on_datagram(0, &pkt, start + Duration::from_millis(22))?;
  }
  let dropped_seq = dropped_seq.expect("expected third Data packet");

  // Receiver emits an immediate ACK notifying backpressure, and `una` must NOT
  // advance past `dropped_seq`.
  srv.poll_transmit(start + Duration::from_millis(23), &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  assert!(
    !pkt_li.is_empty(),
    "flow-control rejection should emit an immediate ACK"
  );
  let mut saw_ack = false;
  for pkt in &pkt_li {
    let mut r = Reader::new(pkt);
    let hdr = Header::decode(&mut r)?;
    let mut frame_li = Vec::new();
    decode_frames(hdr.kind, &mut r, &mut frame_li)?;
    for item in frame_li {
      if let Inbound::Ctl(Frame::Ack(ack)) = item {
        saw_ack = true;
        assert!(
          ack.una <= dropped_seq,
          "dropped pkt seq {dropped_seq} was falsely ACKed via una={}",
          ack.una
        );
        assert!(
          !ack.sack_li.iter().any(|range| dropped_seq >= range.start
            && dropped_seq < range.start.wrapping_add(u32::from(range.len))),
          "dropped pkt seq {dropped_seq} was falsely SACKed"
        );
      }
    }
  }
  assert!(saw_ack, "expected immediate ACK frame on rejection");
  OK
}

#[test]
fn idle_timeout_closes_session_on_poll_transmit_and_schedules_when_overdue() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    idle_timeout: Duration::from_secs(5),
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let (mut cli, _srv) = handshake_pair(cfg.clone(), cfg, start)?;

  let overdue = start + Duration::from_secs(6);
  let dl = cli
    .next_timer(overdue)
    .expect("active idle timeout must remain scheduled even when overdue");
  assert!(dl <= overdue);

  let mut close_cnt = 0usize;
  let sent = cli.poll_transmit(overdue, &mut |_, buf| {
    if has_packet_kind(buf, PacketKind::Close) {
      close_cnt += 1;
    }
    buf.len()
  });
  assert!(sent >= 1);
  assert_eq!(close_cnt, 1, "overdue poll_transmit must emit Close");
  assert_eq!(cli.state(), SessionState::Closed(CloseReason::Timeout));
  OK
}

#[test]
fn ack_trim_sack_to_fit_accounts_for_nack_budget() -> Result<()> {
  let mut ack = AckFrame::new(100, 250);
  ack.target_slot = 1;
  ack.wnd_bytes = 64 * 1024;
  ack.mark_gap(100);
  for idx in 0..NACK_MAX {
    ack.push_nack(200 + idx as u32 * 2);
  }
  for idx in 0..24u32 {
    ack.push_sack(500 + idx * 10, 4);
  }

  let mut no_sack = ack.clone();
  no_sack.sack_li.clear();
  let min_budget = no_sack.encoded_len();
  let budget = min_budget + 8;
  assert!(
    ack.trim_sack_to_fit(budget),
    "trim_sack_to_fit must keep ack valid above fixed + NACK floor"
  );
  assert!(
    ack.encoded_len() <= budget,
    "encoded_len {} exceeded budget {budget}",
    ack.encoded_len()
  );

  let mut wire = vec![0u8; budget];
  let mut w = Writer::new(&mut wire);
  ack.encode(&mut w)?;
  assert!(w.position() <= budget);
  OK
}

#[test]
fn fec_decoder_skips_parity_with_evicted_cached_symbol() {
  let mut enc = FecEncoder::new(4, 1);
  let mut payload_li = Vec::new();
  for i in 0..4usize {
    let payload = vec![0xA0u8 + i as u8; 96 + i * 7];
    let _ = enc.push_data(1 + i as u32, &payload);
    payload_li.push(payload);
  }
  let mut parity_li: [Option<FecParityFrame>; 2] = [None, None];
  assert_eq!(enc.flush(&mut parity_li), 1);
  let p0 = parity_li[0].as_ref().expect("p0");

  let mut dec = FecDecoder::new();
  let mut out = Vec::new();
  // Feed symbols 1, 2, 3 (leaving seq 4 missing).
  for (i, payload) in payload_li.iter().enumerate().take(3) {
    dec.on_data_pkt(1 + i as u32, payload, &mut out);
  }
  // Evict symbol 1..=3 from the 64-slot sym_cache with unrelated symbols.
  for seq in 1_000..1_064u32 {
    dec.on_data_pkt(seq, b"unrelated-burst-payload", &mut out);
  }
  out.clear();
  dec.on_parity(p0, &mut out);
  assert!(
    out.is_empty(),
    "FEC must not reconstruct a corrupt packet after group symbol cache eviction"
  );
}

#[test]
fn flush_dgram_prefers_wider_mtu_path_without_dropping() -> Result<()> {
  let start = Instant::now();
  let cfg_wide = MpConfig {
    mtu_base: MTU_MIN,
    mtu_max: 1450,
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let (mut cli, mut srv) = handshake_pair(cfg_wide.clone(), cfg_wide, start)?;

  // Keep path 0 clamped at `MTU_MIN` (`1200`) and activate wider path 1 (`1450`).
  cli.on_path_emsgsize(
    0,
    usize::from(MTU_MIN) + 1,
    start + Duration::from_millis(2),
  );
  cli.add_path_with_meta(1, loopback_addr(41003), LinkCaps::NONE, 1450, start)?;
  srv.add_path_with_meta(1, loopback_addr(41004), LinkCaps::NONE, 1450, start)?;
  let t1 = start + Duration::from_millis(5);
  let mut pkt_li = Vec::new();
  cli.poll_transmit(t1, &mut |pid, buf| {
    if pid == 1 {
      pkt_li.push(buf.to_vec());
    }
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    srv.on_datagram(1, &pkt, t1)?;
  }
  srv.poll_transmit(t1, &mut |pid, buf| {
    if pid == 1 {
      pkt_li.push(buf.to_vec());
    }
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    cli.on_datagram(1, &pkt, t1)?;
  }
  // Complete initial PMTUD climb on path 1 so it carries 1450B datagrams.
  let t2 = t1 + Duration::from_millis(2);
  cli.poll_transmit(t2, &mut |pid, buf| {
    if pid == 1 {
      pkt_li.push(buf.to_vec());
    }
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    srv.on_datagram(1, &pkt, t2)?;
  }
  srv.poll_transmit(t2, &mut |pid, buf| {
    if pid == 1 {
      pkt_li.push(buf.to_vec());
    }
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    cli.on_datagram(1, &pkt, t2)?;
  }

  let payload = Bytes::from(vec![0x7Du8; 1_260]);
  cli.queue_datagram(payload.clone())?;

  let mut sent_on = None;
  let mut raw_pkt = None;
  cli.poll_transmit(start + Duration::from_millis(10), &mut |pid, buf| {
    if has_packet_kind(buf, PacketKind::Datagram) {
      sent_on = Some(pid);
      raw_pkt = Some(buf.to_vec());
    }
    buf.len()
  });

  assert_eq!(
    sent_on,
    Some(1),
    "wide datagram must route onto wide path 1"
  );
  let pkt = raw_pkt.expect("datagram should be emitted instead of dropped");
  srv.on_datagram(1, &pkt, start + Duration::from_millis(12))?;
  assert_eq!(srv.poll_datagram(), Some(payload));
  OK
}

#[test]
fn dgram_wake_ignores_narrow_mtu_path_without_spinning() -> Result<()> {
  let start = Instant::now();
  let cfg_wide = MpConfig {
    mtu_base: MTU_MIN,
    mtu_max: 1450,
    control_bps: 20_000,
    control_burst_pkt: 1,
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let (mut cli, mut srv) = handshake_pair(cfg_wide.clone(), cfg_wide, start)?;

  cli.on_path_emsgsize(
    0,
    usize::from(MTU_MIN) + 1,
    start + Duration::from_millis(2),
  );
  cli.add_path_with_meta(1, loopback_addr(41005), LinkCaps::NONE, 1450, start)?;
  srv.add_path_with_meta(1, loopback_addr(41006), LinkCaps::NONE, 1450, start)?;
  let t1 = start + Duration::from_millis(5);
  let mut pkt_li = Vec::new();
  for round in 0..2 {
    let t = t1 + Duration::from_millis(round * 2);
    cli.poll_transmit(t, &mut |pid, buf| {
      if pid == 1 {
        pkt_li.push(buf.to_vec());
      }
      buf.len()
    });
    for pkt in pkt_li.drain(..) {
      srv.on_datagram(1, &pkt, t)?;
    }
    srv.poll_transmit(t, &mut |pid, buf| {
      if pid == 1 {
        pkt_li.push(buf.to_vec());
      }
      buf.len()
    });
    for pkt in pkt_li.drain(..) {
      cli.on_datagram(1, &pkt, t)?;
    }
  }

  // Drain path 1's control bucket with a wide datagram while leaving narrow path 0 full,
  // then queue another wide datagram that only fits path 1.
  let t_send = start + Duration::from_millis(10);
  cli.queue_datagram(Bytes::from(vec![0x5Au8; 1_260]))?;
  cli.poll_transmit(t_send, &mut |_, buf| buf.len());

  cli.queue_datagram(Bytes::from(vec![0x5Bu8; 1_260]))?;
  cli.poll_transmit(t_send, &mut |_, buf| buf.len());
  if let Some(wake) = cli.next_timer(t_send) {
    assert!(
      wake > t_send,
      "dgram_wake must not return now on narrow path 0 while wide path 1 is throttled"
    );
  }
  OK
}

#[test]
fn ack_delay_clamped_and_never_collapses_rtt_below_min_rtt() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let (mut cli, _srv) = handshake_pair(cfg.clone(), cfg, start)?;

  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"rtt-sample-0"))?;
  let mut pkt_li = Vec::new();
  let t_send0 = start + Duration::from_millis(5);
  cli.poll_transmit(t_send0, &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  let first_seq = pkt_li
    .iter()
    .filter_map(|p| Header::decode(&mut Reader::new(p)).ok())
    .find(|h| h.kind == PacketKind::Data)
    .expect("first Data packet")
    .pkt_seq;

  // First ACK arrives 10ms later with an oversized `ack_delay_us = 10s`.
  let mut ack0 = AckFrame::new(first_seq + 1, 10_000_000);
  ack0.wnd_bytes = 64 * 1024;
  let mut buf = [0u8; 256];
  let hdr0 = Header::new(PacketKind::Ack, cli.conv(), 0).with_slot(0);
  let n0 = encode_packet(&mut buf, &hdr0, &[Inbound::Ctl(Frame::Ack(Box::new(ack0)))])?;
  cli.on_datagram(0, &buf[..n0], t_send0 + Duration::from_millis(10))?;

  let srtt0 = cli.path_srtt(0).expect("path 0 srtt");
  assert!(
    srtt0 >= Duration::from_millis(5),
    "clamped ack_delay must not collapse first RTT sample to 1us: {srtt0:?}"
  );

  // Second sample has latest_rtt = 10ms and ack_delay = 15ms (within max_ack_delay=50ms
  // but > latest_rtt - min_rtt); RFC 9002 §5.3 must keep latest_rtt instead of 0.
  cli.queue_send(stream, Bytes::from_static(b"rtt-sample-1"))?;
  pkt_li.clear();
  let t_send1 = t_send0 + Duration::from_millis(20);
  cli.poll_transmit(t_send1, &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  let second_seq = pkt_li
    .iter()
    .filter_map(|p| Header::decode(&mut Reader::new(p)).ok())
    .find(|h| h.kind == PacketKind::Data)
    .expect("second Data packet")
    .pkt_seq;
  let mut ack1 = AckFrame::new(second_seq + 1, 15_000);
  ack1.wnd_bytes = 64 * 1024;
  let n1 = encode_packet(&mut buf, &hdr0, &[Inbound::Ctl(Frame::Ack(Box::new(ack1)))])?;
  cli.on_datagram(0, &buf[..n1], t_send1 + Duration::from_millis(10))?;

  let srtt1 = cli.path_srtt(0).expect("path 0 srtt");
  assert!(
    srtt1 >= Duration::from_millis(5),
    "ack_delay > latest_rtt - min_rtt must not collapse srtt: {srtt1:?}"
  );
  OK
}

#[test]
fn skip_seq_unknown_slot_does_not_poison_other_path() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let (cli, mut srv) = handshake_pair(cfg.clone(), cfg, start)?;

  // Establish `peer_slot = Some(0)` on server path 0 by delivering packet seq 1.
  let conv = srv.conv();
  let mut buf = [0u8; 256];
  let data_hdr = Header::new(PacketKind::Data, conv, 1).with_slot(0);
  let df1 = DataFrame {
    stream_id: 1,
    msg_seq: 0,
    frag_offset: 0,
    msg_len: 3,
    flags: 0,
    payload: Bytes::from_static(b"one"),
  };
  let n1 = encode_packet(&mut buf, &data_hdr, &[Inbound::Data(df1)])?;
  srv.on_datagram(0, &buf[..n1], start + Duration::from_millis(1))?;
  let una_before = srv.debug_una(0);

  // Inject a SkipSeq targeting an unknown/retired slot 99 for seq = una_before on path 0.
  let skip_hdr = Header::new(PacketKind::Ack, conv, 0).with_slot(0);
  let mut ack = AckFrame::new(1, 0);
  ack.wnd_bytes = 64 * 1024;
  let n_skip = encode_packet(
    &mut buf,
    &skip_hdr,
    &[
      Inbound::Ctl(Frame::Ack(Box::new(ack))),
      Inbound::Ctl(Frame::SkipSeq(SkipSeq {
        slot: 99,
        seq: una_before,
      })),
    ],
  )?;
  srv.on_datagram(0, &buf[..n_skip], start + Duration::from_millis(2))?;
  assert_eq!(
    srv.debug_una(0),
    una_before,
    "SkipSeq for unknown slot 99 must not advance path 0 una"
  );
  let _ = cli;
  OK
}

#[test]
fn malformed_stream_frames_do_not_pin_zombie_blocks_or_overflow() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let (_cli, mut srv) = handshake_pair(cfg.clone(), cfg, start)?;
  let conv = srv.conv();
  let mut buf = [0u8; 256];

  // 1) Empty non-FIN OOO frame must not allocate a zombie Block.
  let h1 = Header::new(PacketKind::Data, conv, 1).with_slot(0);
  let n1 = encode_packet(
    &mut buf,
    &h1,
    &[Inbound::Data(DataFrame {
      stream_id: 1,
      msg_seq: 5,
      frag_offset: 0,
      msg_len: 0,
      flags: 0,
      payload: Bytes::new(),
    })],
  )?;
  srv.on_datagram(0, &buf[..n1], start + Duration::from_millis(1))?;
  assert_eq!(srv.debug_block_cnt(), 0);

  // 2) Out-of-bounds / u32-overflowing fragment offset must be rejected.
  let h2 = Header::new(PacketKind::Data, conv, 2).with_slot(0);
  let n2 = encode_packet(
    &mut buf,
    &h2,
    &[Inbound::Data(DataFrame {
      stream_id: 1,
      msg_seq: 6,
      frag_offset: u32::MAX - 2,
      msg_len: 10,
      flags: 0,
      payload: Bytes::from_static(b"12345"),
    })],
  )?;
  srv.on_datagram(0, &buf[..n2], start + Duration::from_millis(2))?;
  assert_eq!(srv.debug_block_cnt(), 0);

  // 3) Out-of-order post-FIN frame must not pin stream_of after FIN delivers.
  let h3 = Header::new(PacketKind::Data, conv, 3).with_slot(0);
  let n3 = encode_packet(
    &mut buf,
    &h3,
    &[Inbound::Data(DataFrame {
      stream_id: 3,
      msg_seq: 0,
      frag_offset: 0,
      msg_len: 3,
      flags: FLAG_FIN,
      payload: Bytes::from_static(b"fin"),
    })],
  )?;
  srv.on_datagram(0, &buf[..n3], start + Duration::from_millis(3))?;
  let h4 = Header::new(PacketKind::Data, conv, 4).with_slot(0);
  let n4 = encode_packet(
    &mut buf,
    &h4,
    &[Inbound::Data(DataFrame {
      stream_id: 3,
      msg_seq: 1,
      frag_offset: 0,
      msg_len: 4,
      flags: 0,
      payload: Bytes::from_static(b"junk"),
    })],
  )?;
  srv.on_datagram(0, &buf[..n4], start + Duration::from_millis(4))?;
  let chunk = srv.poll_chunk().expect("FIN chunk");
  assert!(chunk.fin);
  assert_eq!(srv.debug_block_cnt(), 0);
  assert_eq!(srv.stream_cnt(), 0);
  OK
}

#[test]
fn draining_path_arms_pto_timer_and_completes_repair() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    mtu_max: MTU_BASE,
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let (mut cli, mut srv) = handshake_pair(cfg.clone(), cfg, start)?;

  // Add second path so path 0 can drain while path 1 repairs lost flight packets.
  cli.add_path(1, loopback_addr(41012), start)?;
  srv.add_path(1, loopback_addr(41011), start)?;
  let mut pkt_li = Vec::new();
  cli.poll_transmit(start + Duration::from_millis(1), &mut |pid, buf| {
    if pid == 1 {
      pkt_li.push(buf.to_vec());
    }
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    srv.on_datagram(1, &pkt, start + Duration::from_millis(1))?;
  }
  srv.poll_transmit(start + Duration::from_millis(1), &mut |pid, buf| {
    if pid == 1 {
      pkt_li.push(buf.to_vec());
    }
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    cli.on_datagram(1, &pkt, start + Duration::from_millis(1))?;
  }
  // Flush any pending ACK from handshake/path-1 probe so only the draining PTO timer remains.
  cli.poll_transmit(start + Duration::from_millis(1), &mut |_, buf| buf.len());

  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"drain-pto-payload"))?;
  cli.finish_stream(stream)?;
  let t_tx = start + Duration::from_millis(2);
  cli.poll_transmit(t_tx, &mut |_, buf| buf.len());

  // Put path 0 into Draining while its packet is still in flight (lost).
  cli.drain_path(0);
  let mut out = Vec::new();
  cli.path_stat_into(&mut out);
  assert_eq!(out[0].state, PathState::Draining);

  // `next_timer` must stay armed for path 0's PTO instead of returning `None`/idle.
  let dl = cli
    .next_timer(t_tx)
    .expect("draining path with flight must arm PTO timer");
  assert!(
    dl <= t_tx + Duration::from_secs(3),
    "draining PTO deadline too far: {:?}",
    dl - t_tx
  );
  cli.poll_transmit(dl, &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  assert!(!pkt_li.is_empty(), "draining PTO must emit repair");
  cli.path_stat_into(&mut out);
  assert_eq!(
    out[0].state,
    PathState::Closed,
    "draining path must close once flight empties"
  );
  OK
}

#[test]
fn full_sack_ack_packet_never_exceeds_path_mtu() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    mtu_base: MTU_MIN,
    mtu_max: MTU_MIN,
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let (_cli, mut srv) = handshake_pair(cfg.clone(), cfg, start)?;
  let conv = srv.conv();
  let mut buf = [0u8; 256];

  // Create >200 non-contiguous OOO holes using large seq gaps so SACK + varints exceed MTU_MIN.
  for idx in 0..220u32 {
    let pkt_seq = 10 + idx * 1000;
    let hdr = Header::new(PacketKind::Data, conv, pkt_seq).with_slot(0);
    let n = encode_packet(
      &mut buf,
      &hdr,
      &[Inbound::Data(DataFrame {
        stream_id: 1,
        msg_seq: idx,
        frag_offset: 0,
        msg_len: 1,
        flags: 0,
        payload: Bytes::from_static(b"a"),
      })],
    )?;
    srv.on_datagram(0, &buf[..n], start + Duration::from_millis(1))?;
  }

  let mut max_len = 0usize;
  srv.poll_transmit(start + Duration::from_millis(2), &mut |_, pkt| {
    max_len = max_len.max(pkt.len());
    pkt.len()
  });
  assert!(max_len > 0);
  assert!(
    max_len <= usize::from(MTU_MIN),
    "ACK packet {max_len} exceeded path MTU {MTU_MIN}"
  );
  OK
}

#[test]
fn mismatched_hello_and_hello_ack_do_not_mutate_path_or_una() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };

  // 1) Handshaking Client ignores HelloAck with wrong nonce_echo without promoting Probe or advancing una.
  let mut raw_cli = MpSession::new(Role::Client, cfg.clone(), vec![41031], start)?;
  raw_cli.add_path(0, loopback_addr(41032), start)?;
  let bogus_ha = HelloAck {
    nonce: [0xAB; 16],
    nonce_echo: [0xCD; 16],
    conv_id: 999,
    port_li: vec![41032],
    caps: 0,
    mtu: MTU_BASE,
    init_wnd: 64 * 1024,
    cc_mode: CongestionMode::Highspeed,
  };
  let mut buf = [0u8; 256];
  let ha_hdr = Header::new(PacketKind::HelloAck, 999, 0).with_slot(0);
  let n_ha = encode_packet(
    &mut buf,
    &ha_hdr,
    &[Inbound::Ctl(Frame::HelloAck(Box::new(bogus_ha)))],
  )?;
  raw_cli.on_datagram(0, &buf[..n_ha], start + Duration::from_millis(1))?;
  assert_eq!(raw_cli.state(), SessionState::Handshaking);
  assert_eq!(raw_cli.debug_una(0), 0);
  let mut stat_li = Vec::new();
  raw_cli.path_stat_into(&mut stat_li);
  assert_eq!(stat_li[0].state, PathState::Probe);

  // 2) Active Server ignores spoofed Hello with wrong nonce on Probe path 1 without promoting or polluting una.
  let (_cli, mut srv) = handshake_pair(cfg.clone(), cfg, start)?;
  srv.add_path(1, loopback_addr(41033), start + Duration::from_millis(2))?;
  let bogus_hello = Hello {
    nonce: [0xEE; 16],
    port_li: vec![41033],
    caps: 0,
    mtu: MTU_BASE,
    init_wnd: 64 * 1024,
    cc_mode: CongestionMode::Highspeed,
  };
  let h_hdr = Header::new(PacketKind::Hello, 0, 0).with_slot(1);
  let n_h = encode_packet(
    &mut buf,
    &h_hdr,
    &[Inbound::Ctl(Frame::Hello(Box::new(bogus_hello)))],
  )?;
  srv.on_datagram(1, &buf[..n_h], start + Duration::from_millis(3))?;
  assert_eq!(srv.debug_una(1), 0);
  srv.path_stat_into(&mut stat_li);
  assert_eq!(stat_li[1].state, PathState::Probe);
  OK
}

#[test]
fn stream_prunes_post_fin_ooo_blocks_and_rejects_inconsistent_msg_len() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let (_cli, mut srv) = handshake_pair(cfg.clone(), cfg, start)?;
  let conv = srv.conv();
  let mut buf = [0u8; 512];

  // 1) Ordered stream: complete OOO msg_seq=1 arrives before msg_seq=0 (FIN).
  let p_post = encode_packet(
    &mut buf,
    &Header::new(PacketKind::Data, conv, 1).with_slot(0),
    &[Inbound::Data(DataFrame {
      stream_id: 1,
      msg_seq: 1,
      frag_offset: 0,
      msg_len: 4,
      flags: 0,
      payload: Bytes::from_static(b"post"),
    })],
  )?;
  srv.on_datagram(0, &buf[..p_post], start + Duration::from_millis(1))?;
  let p_fin = encode_packet(
    &mut buf,
    &Header::new(PacketKind::Data, conv, 2).with_slot(0),
    &[Inbound::Data(DataFrame {
      stream_id: 1,
      msg_seq: 0,
      frag_offset: 0,
      msg_len: 3,
      flags: FLAG_FIN,
      payload: Bytes::from_static(b"fin"),
    })],
  )?;
  srv.on_datagram(0, &buf[..p_fin], start + Duration::from_millis(2))?;
  let c1 = srv.poll_chunk().expect("FIN chunk");
  assert_eq!(c1.data.as_ref(), b"fin");
  assert!(c1.fin);
  assert!(
    srv.poll_chunk().is_none(),
    "post-FIN OOO block must not deliver after FIN"
  );
  assert_eq!(srv.debug_block_cnt(), 0);
  assert_eq!(srv.stream_cnt(), 0);
  assert_eq!(srv.stats().buffered, 0);

  // 2) Inconsistent msg_len on an existing reassembly block must be rejected.
  let p_part = encode_packet(
    &mut buf,
    &Header::new(PacketKind::Data, conv, 3).with_slot(0),
    &[Inbound::Data(DataFrame {
      stream_id: 3,
      msg_seq: 0,
      frag_offset: 0,
      msg_len: 20,
      flags: 0,
      payload: Bytes::from_static(b"0123456789"),
    })],
  )?;
  srv.on_datagram(0, &buf[..p_part], start + Duration::from_millis(3))?;
  let first = srv.poll_chunk().expect("streaming prefix");
  assert_eq!(first.data.as_ref(), b"0123456789");
  assert!(!first.fin);

  let p_shrink = encode_packet(
    &mut buf,
    &Header::new(PacketKind::Data, conv, 4).with_slot(0),
    &[Inbound::Data(DataFrame {
      stream_id: 3,
      msg_seq: 0,
      frag_offset: 0,
      msg_len: 5,
      flags: FLAG_FIN,
      payload: Bytes::from_static(b"01234"),
    })],
  )?;
  srv.on_datagram(0, &buf[..p_shrink], start + Duration::from_millis(4))?;
  assert!(
    srv.poll_chunk().is_none(),
    "shrunk msg_len must not prematurely complete block with FIN"
  );
  assert_eq!(srv.stream_cnt(), 1);
  OK
}

#[test]
fn rebind_unvalidated_server_path_mid_pmtud_does_not_spin_next_timer() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    mtu_base: MTU_MIN,
    mtu_max: 1472,
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let (mut cli, mut srv) = handshake_pair(cfg.clone(), cfg, start)?;

  // Validate server path 0 and complete one partial PMTUD climb (1472 fails or 1380 succeeds).
  let mut pkt_li = Vec::new();
  let t1 = start + Duration::from_millis(5);
  // Send a small Data packet from client so server path 0 is validated.
  let sid = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(sid, Bytes::from_static(b"hi"))?;
  cli.poll_transmit(t1, &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    srv.on_datagram(0, &pkt, t1)?;
  }
  // Server emits initial 1472 probe; client rejects/ignores it, server drops hi via EMSGSIZE to 1400
  // and succeeds at 1380, leaving ready_at_ns set while lo (1380) < ceiling (1472).
  srv.poll_transmit(t1, &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  pkt_li.clear();
  srv.on_path_emsgsize(0, 1400, t1 + Duration::from_millis(1));
  srv.poll_transmit(t1 + Duration::from_millis(1), &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    cli.on_datagram(0, &pkt, t1 + Duration::from_millis(1))?;
  }
  cli.poll_transmit(t1 + Duration::from_millis(2), &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    srv.on_datagram(0, &pkt, t1 + Duration::from_millis(2))?;
  }

  // Rebind server path 0 (`validated = false`, `rx_unverified = 0`, `tx_unverified = 0`).
  let t2 = t1 + Duration::from_millis(3);
  srv.rebind_path(0, loopback_addr(41099), t2);
  srv.poll_transmit(t2, &mut |_, buf| buf.len());
  if let Some(wake) = srv.next_timer(t2) {
    assert!(
      wake > t2,
      "unvalidated server path mid-PMTUD must not busy-spin next_timer at {t2:?}"
    );
  }
  OK
}

#[test]
fn unvalidated_server_probe_path_and_exact_handshake_timeout_do_not_spin() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    handshake_timeout: Duration::from_secs(2),
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };

  // 1) Exact handshake_timeout deadline closes immediately instead of spinning `next_timer == now`.
  let short_cfg = MpConfig {
    handshake_timeout: Duration::from_millis(200),
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let mut raw_cli = MpSession::new(Role::Client, short_cfg, vec![41041], start)?;
  raw_cli.add_path(0, loopback_addr(41042), start)?;
  raw_cli.poll_transmit(start, &mut |_, buf| buf.len());
  let deadline = start + Duration::from_millis(200);
  assert_eq!(raw_cli.next_timer(deadline), Some(deadline));
  raw_cli.poll_transmit(deadline, &mut |_, buf| buf.len());
  assert_eq!(raw_cli.state(), SessionState::Closed(CloseReason::Timeout));
  assert!(raw_cli.next_timer(deadline).is_none());

  // 2) Active Server with an unvalidated Probe path (`rx_unverified = 0`) must not spin `next_timer`.
  let (_cli, mut srv) = handshake_pair(cfg.clone(), cfg, start)?;
  let t1 = start + Duration::from_millis(5);
  srv.add_path(1, loopback_addr(41043), t1)?;
  srv.poll_transmit(t1, &mut |_, buf| buf.len());
  if let Some(wake) = srv.next_timer(t1) {
    assert!(
      wake > t1,
      "unvalidated server Probe path must not busy-spin next_timer at {t1:?}"
    );
  }
  OK
}

#[test]
fn empty_send_chunks_do_not_overflow_stack() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    idle_timeout: Duration::ZERO,
    keepalive: Duration::from_secs(3600),
    ..Default::default()
  };
  let (mut cli, mut srv) = handshake_pair(cfg.clone(), cfg, start)?;
  let sid = cli.open_stream(StreamClass::Highspeed, true);
  for _ in 0..20_000 {
    cli.queue_send(sid, Bytes::new())?;
  }
  cli.queue_send(sid, Bytes::from_static(b"tail"))?;
  cli.finish_stream(sid)?;

  let mut pkt_li = Vec::new();
  cli.poll_transmit(start + Duration::from_millis(2), &mut |_, buf| {
    pkt_li.push(buf.to_vec());
    buf.len()
  });
  for pkt in pkt_li.drain(..) {
    srv.on_datagram(0, &pkt, start + Duration::from_millis(3))?;
  }
  let chunk = srv.poll_chunk().expect("tail chunk after empty chunks");
  assert_eq!(chunk.data.as_ref(), b"tail");
  assert!(chunk.fin);
  OK
}

#[test]
fn server_arms_data_pto_while_hello_ack_still_in_flight() -> Result<()> {
  let start = Instant::now();
  let cfg = MpConfig {
    idle_timeout: Duration::ZERO,
    keepalive: Duration::ZERO,
    ..Default::default()
  };
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![41051], start)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![41052], start)?;
  cli.add_path(0, loopback_addr(41052), start)?;
  srv.add_path(0, loopback_addr(41051), start)?;

  let mut to_srv = Vec::new();
  cli.poll_transmit(start, &mut |_, buf| {
    to_srv.push(buf.to_vec());
    buf.len()
  });
  // Client also retransmits Hello before receiving HelloAck (expanding server's anti-amp budget).
  cli.poll_transmit(start + Duration::from_millis(400), &mut |_, buf| {
    to_srv.push(buf.to_vec());
    buf.len()
  });
  for pkt in to_srv {
    srv.on_datagram(0, &pkt, start)?;
  }
  assert!(srv.is_active());

  // Server emits HelloAck (seq 0) + initial Data (seq 1) before client sends any Data/ACK.
  let sid = srv.open_stream(StreamClass::Highspeed, true);
  srv.queue_send(sid, Bytes::from_static(b"server-push"))?;
  let mut tx_li = Vec::new();
  srv.poll_transmit(start, &mut |_, buf| {
    tx_li.push(buf.to_vec());
    buf.len()
  });
  assert!(
    tx_li.iter().any(|p| has_packet_kind(p, PacketKind::Data)),
    "expected initial Data packet alongside HelloAck"
  );

  // Even with HelloAck still sitting in flight (client's ACK and server's Data lost),
  // next_timer must arm the Data packet's PTO instead of returning None.
  let dl = srv
    .next_timer(start)
    .expect("Data behind HelloAck must arm PTO timer");
  assert!(
    dl <= start + Duration::from_secs(3),
    "Data PTO deadline too far: {:?}",
    dl - start
  );
  let mut rtx_data = 0usize;
  srv.poll_transmit(dl, &mut |_, buf| {
    if has_packet_kind(buf, PacketKind::Data) {
      rtx_data += 1;
    }
    buf.len()
  });
  assert_eq!(rtx_data, 1, "PTO must retransmit Data behind HelloAck");
  OK
}

#[test]
fn empty_control_header_does_not_mutate_path_or_una() -> Result<()> {
  let start = Instant::now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![41061], start)?;
  cli.add_path(0, loopback_addr(41062), start)?;

  let mut hdr_only = [0u8; HEADER_LEN];
  let mut w = Writer::new(&mut hdr_only);
  Header::new(PacketKind::HelloAck, 777, 42)
    .with_slot(0)
    .encode(&mut w)?;
  cli.on_datagram(0, &hdr_only, start + Duration::from_millis(1))?;

  assert_eq!(cli.state(), SessionState::Handshaking);
  assert_eq!(cli.debug_una(0), 0);
  let mut stat_li = Vec::new();
  cli.path_stat_into(&mut stat_li);
  assert_eq!(stat_li[0].state, PathState::Probe);
  OK
}
