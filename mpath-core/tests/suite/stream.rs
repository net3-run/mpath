//! Regression tests for strictly at-most-once stream delivery across
//! single-fragment and multi-fragment duplicates on ordered and unordered streams.

use std::time::{Duration, Instant};

use aok::{OK, Void};
use bytes::Bytes;
use mpath_cc::CongestionMode;
use mpath_codec::{Reader, Writer};
use mpath_core::{
  MpConfig, MpSession, Role, StreamClass,
  wire::{
    AckFrame, DataFrame, FLAG_FIN, FLAG_UNORDERED_OK, Frame, HEADER_LEN, Header, HelloAck, Inbound,
    PING_ECHO_BIT, PacketKind, encode_packet,
  },
};
use mpath_link::{LinkAddr, LinkKind};

fn test_addr(port: u16) -> LinkAddr {
  let mut addr = LinkAddr::unspec(LinkKind::UdpV4);
  addr.ip[12..16].copy_from_slice(&[127, 0, 0, 1]);
  addr.port_hint = port;
  addr
}

/// Completes a 2-path handshake between a client and server `MpSession`.
fn establish_pair(now: Instant) -> aok::Result<(MpSession, MpSession)> {
  let cfg = MpConfig::default();
  let mut client = MpSession::new(Role::Client, cfg.clone(), vec![41000, 41001], now)?;
  let mut server = MpSession::new(Role::Server, cfg, vec![42000, 42001], now)?;
  for (i, port) in [42000u16, 42001].into_iter().enumerate() {
    client.add_path(u16::try_from(i)?, test_addr(port), now)?;
  }
  for (i, port) in [41000u16, 41001].into_iter().enumerate() {
    server.add_path(u16::try_from(i)?, test_addr(port), now)?;
  }

  let mut to_srv = Vec::new();
  client.poll_transmit(now, &mut |path_id, buf| {
    to_srv.push((path_id, buf.to_vec()));
    buf.len()
  });
  for (path_id, pkt) in to_srv {
    let _ = server.on_datagram(path_id, &pkt, now)?;
  }

  let mut to_cli = Vec::new();
  server.poll_transmit(now, &mut |path_id, buf| {
    to_cli.push((path_id, buf.to_vec()));
    buf.len()
  });
  for (path_id, pkt) in to_cli {
    let _ = client.on_datagram(path_id, &pkt, now)?;
  }
  assert!(client.is_active());
  assert!(server.is_active());
  Ok((client, server))
}

fn encode_data_pkt(conv: u32, path_slot: u8, pkt_seq: u32, df: DataFrame) -> aok::Result<Vec<u8>> {
  let mut buf = vec![0u8; 1500];
  let header = Header::new(PacketKind::Data, conv, pkt_seq).with_slot(path_slot);
  let len = encode_packet(&mut buf, &header, &[Inbound::Data(df)])?;
  buf.truncate(len);
  Ok(buf)
}

fn drain_chunks(session: &mut MpSession) -> Vec<(Vec<u8>, bool)> {
  let mut out = Vec::new();
  while let Some(chunk) = session.poll_chunk() {
    out.push((chunk.data.to_vec(), chunk.fin));
  }
  out
}

#[test]
fn ordered_duplicate_single_and_multi_frag() -> Void {
  let now = Instant::now();
  let (client, mut server) = establish_pair(now)?;
  let conv = client.conv();

  // msg_seq 0: single-fragment block.
  let pkt0 = encode_data_pkt(
    conv,
    0,
    1,
    DataFrame {
      stream_id: 1,
      msg_seq: 0,
      frag_offset: 0,
      msg_len: 5,
      flags: 0,
      payload: Bytes::from_static(b"alpha"),
    },
  )?;

  // msg_seq 1: two-fragment block delivered out of order before msg_seq 0 duplicate tests.
  let pkt1_a = encode_data_pkt(
    conv,
    0,
    2,
    DataFrame {
      stream_id: 1,
      msg_seq: 1,
      frag_offset: 0,
      msg_len: 8,
      flags: 0,
      payload: Bytes::from_static(b"beta"),
    },
  )?;
  let pkt1_b = encode_data_pkt(
    conv,
    1,
    1,
    DataFrame {
      stream_id: 1,
      msg_seq: 1,
      frag_offset: 4,
      msg_len: 8,
      flags: FLAG_FIN,
      payload: Bytes::from_static(b"1234"),
    },
  )?;

  // Arrive msg_seq 1 out of order first, plus a duplicate of its first fragment while cached.
  server.on_datagram(0, &pkt1_a, now)?;
  server.on_datagram(1, &pkt1_b, now)?;
  server.on_datagram(1, &pkt1_a, now)?;
  assert!(drain_chunks(&mut server).is_empty());
  assert_eq!(server.stats().buffered, 8);
  assert_eq!(server.debug_block_cnt(), 1);

  // Deliver msg_seq 0, which drains msg_seq 0 and msg_seq 1 in order.
  server.on_datagram(0, &pkt0, now)?;
  let delivered = drain_chunks(&mut server);
  let combined: Vec<u8> = delivered
    .iter()
    .flat_map(|(d, _)| d.iter().copied())
    .collect();
  assert_eq!(
    combined,
    b"alpha"
      .iter()
      .chain(b"beta1234")
      .copied()
      .collect::<Vec<u8>>()
  );
  assert_eq!(delivered.iter().filter(|(_, fin)| *fin).count(), 1);
  assert_eq!(server.stats().buffered, 0);
  assert_eq!(server.debug_block_cnt(), 0);

  // Replay single-fragment and multi-fragment duplicates across both paths.
  for _ in 0..3 {
    server.on_datagram(0, &pkt0, now)?;
    server.on_datagram(1, &pkt0, now)?;
    server.on_datagram(0, &pkt1_a, now)?;
    server.on_datagram(1, &pkt1_b, now)?;
  }
  assert!(
    drain_chunks(&mut server).is_empty(),
    "duplicate packets must never redeliver on ordered stream"
  );
  assert_eq!(server.stats().buffered, 0);
  assert_eq!(server.debug_block_cnt(), 0);
  OK
}

#[test]
fn unordered_duplicate_single_and_multi_frag() -> Void {
  let now = Instant::now();
  let (client, mut server) = establish_pair(now)?;
  let conv = client.conv();

  // msg_seq 2 (multi-fragment, arrives first)
  let pkt2_a = encode_data_pkt(
    conv,
    0,
    1,
    DataFrame {
      stream_id: 3,
      msg_seq: 2,
      frag_offset: 0,
      msg_len: 6,
      flags: FLAG_UNORDERED_OK,
      payload: Bytes::from_static(b"two"),
    },
  )?;
  let pkt2_b = encode_data_pkt(
    conv,
    1,
    1,
    DataFrame {
      stream_id: 3,
      msg_seq: 2,
      frag_offset: 3,
      msg_len: 6,
      flags: FLAG_UNORDERED_OK,
      payload: Bytes::from_static(b"TWO"),
    },
  )?;

  // msg_seq 0 (single-fragment)
  let pkt0 = encode_data_pkt(
    conv,
    0,
    2,
    DataFrame {
      stream_id: 3,
      msg_seq: 0,
      frag_offset: 0,
      msg_len: 4,
      flags: FLAG_UNORDERED_OK,
      payload: Bytes::from_static(b"zero"),
    },
  )?;

  // msg_seq 1 (multi-fragment with FIN)
  let pkt1_a = encode_data_pkt(
    conv,
    0,
    3,
    DataFrame {
      stream_id: 3,
      msg_seq: 1,
      frag_offset: 0,
      msg_len: 6,
      flags: FLAG_UNORDERED_OK,
      payload: Bytes::from_static(b"one"),
    },
  )?;
  let pkt1_b = encode_data_pkt(
    conv,
    1,
    2,
    DataFrame {
      stream_id: 3,
      msg_seq: 1,
      frag_offset: 3,
      msg_len: 6,
      flags: FLAG_UNORDERED_OK | FLAG_FIN,
      payload: Bytes::from_static(b"ONE"),
    },
  )?;

  // Deliver msg_seq 2 out of order, then immediately replay its fragments.
  server.on_datagram(0, &pkt2_a, now)?;
  server.on_datagram(1, &pkt2_b, now)?;
  let first = drain_chunks(&mut server);
  let first_bytes: Vec<u8> = first.iter().flat_map(|(d, _)| d.iter().copied()).collect();
  assert_eq!(first_bytes, b"twoTWO");
  assert_eq!(server.stats().buffered, 0);
  assert_eq!(server.debug_block_cnt(), 0);

  // Replay msg_seq 2 while msg_seq 0 and 1 are still unseen (in delivered_ooo).
  server.on_datagram(1, &pkt2_a, now)?;
  server.on_datagram(0, &pkt2_b, now)?;
  assert!(drain_chunks(&mut server).is_empty());
  assert_eq!(server.stats().buffered, 0);
  assert_eq!(server.debug_block_cnt(), 0);

  // Deliver msg_seq 0, then replay it.
  server.on_datagram(0, &pkt0, now)?;
  let second = drain_chunks(&mut server);
  assert_eq!(second, vec![(b"zero".to_vec(), false)]);
  server.on_datagram(1, &pkt0, now)?;
  assert!(drain_chunks(&mut server).is_empty());
  assert_eq!(server.stats().buffered, 0);
  assert_eq!(server.debug_block_cnt(), 0);

  // Deliver msg_seq 1 (advances delivered_una past 0, 1, 2), then replay everything.
  server.on_datagram(0, &pkt1_a, now)?;
  server.on_datagram(1, &pkt1_b, now)?;
  let third = drain_chunks(&mut server);
  let third_bytes: Vec<u8> = third.iter().flat_map(|(d, _)| d.iter().copied()).collect();
  assert_eq!(third_bytes, b"oneONE");
  assert_eq!(third.iter().filter(|(_, fin)| *fin).count(), 1);
  assert_eq!(server.stats().buffered, 0);
  assert_eq!(server.debug_block_cnt(), 0);

  for _ in 0..3 {
    server.on_datagram(0, &pkt0, now)?;
    server.on_datagram(1, &pkt1_a, now)?;
    server.on_datagram(0, &pkt1_b, now)?;
    server.on_datagram(1, &pkt2_a, now)?;
    server.on_datagram(0, &pkt2_b, now)?;
  }
  assert!(
    drain_chunks(&mut server).is_empty(),
    "duplicate packets must never redeliver on unordered stream"
  );
  assert_eq!(server.stats().buffered, 0);
  assert_eq!(server.debug_block_cnt(), 0);
  OK
}

#[test]
fn ping_echo_terminates_without_loop_and_hello_rtx_wakes_promptly() -> Void {
  let t0 = Instant::now();
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![41010], t0)?;
  client.add_path(0, test_addr(42010), t0)?;
  let emitted = client.poll_transmit(t0, &mut |_, _| usize::MAX);
  assert!(emitted > 0);
  let dl = client.next_timer(t0).expect("handshaking timer due");
  assert!(
    dl.saturating_duration_since(t0) < Duration::from_secs(1),
    "handshake next_timer must schedule HELLO_RTX (~300ms), got {:?}",
    dl.saturating_duration_since(t0)
  );

  let (mut cli, mut srv) = establish_pair(t0)?;
  let conv = cli.conv();
  let mut buf = [0u8; 256];
  let hdr = Header::new(PacketKind::Ping, conv, 500).with_slot(0);
  let n = encode_packet(&mut buf, &hdr, &[Inbound::Ctl(Frame::Ping(1234))])?;
  let _ = srv.on_datagram(0, &buf[..n], t0)?;
  let mut echoed_ping = Vec::new();
  srv.poll_transmit(t0, &mut |_, pkt| {
    if Header::decode_slice(pkt).is_ok_and(|h| h.kind == PacketKind::Ping) {
      echoed_ping.push(pkt.to_vec());
    }
    pkt.len()
  });
  assert_eq!(echoed_ping.len(), 1);

  for pkt in echoed_ping {
    let _ = cli.on_datagram(0, &pkt, t0)?;
  }
  let mut reply_cnt = 0usize;
  cli.poll_transmit(t0, &mut |_, pkt| {
    if Header::decode_slice(pkt).is_ok_and(|h| h.kind == PacketKind::Ping) {
      reply_cnt += 1;
    }
    pkt.len()
  });
  assert_eq!(
    reply_cnt, 0,
    "echoed Ping ({PING_ECHO_BIT:#x}) must terminate instead of ping-ponging forever"
  );
  OK
}

#[test]
fn session_recv_wnd_and_local_bidi_reclaim_prevent_oom_and_resurrection() -> Void {
  let t0 = Instant::now();
  let cfg = MpConfig {
    recv_wnd_max: 2_000,
    init_wnd: 2_000,
    ..Default::default()
  };
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![41020], t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![42020], t0)?;
  cli.add_path(0, test_addr(42020), t0)?;
  srv.add_path(0, test_addr(41020), t0)?;
  let mut to_srv = Vec::new();
  cli.poll_transmit(t0, &mut |_, pkt| {
    to_srv.push(pkt.to_vec());
    pkt.len()
  });
  for pkt in to_srv {
    let _ = srv.on_datagram(0, &pkt, t0)?;
  }
  let mut to_cli = Vec::new();
  srv.poll_transmit(t0, &mut |_, pkt| {
    to_cli.push(pkt.to_vec());
    pkt.len()
  });
  for pkt in to_cli {
    let _ = cli.on_datagram(0, &pkt, t0)?;
  }

  let conv = srv.conv();
  // Two streams each sending 1200 B OOO offset-1 fragments would exceed 2000 B session recv_wnd.
  let p1 = encode_data_pkt(
    conv,
    0,
    10,
    DataFrame {
      stream_id: 2,
      msg_seq: 0,
      frag_offset: 1,
      msg_len: 1300,
      flags: FLAG_FIN,
      payload: Bytes::from(vec![b'a'; 1200]),
    },
  )?;
  let p2 = encode_data_pkt(
    conv,
    0,
    11,
    DataFrame {
      stream_id: 4,
      msg_seq: 0,
      frag_offset: 1,
      msg_len: 1300,
      flags: FLAG_FIN,
      payload: Bytes::from(vec![b'b'; 1200]),
    },
  )?;
  let _ = cli.on_datagram(0, &p1, t0)?;
  let _ = cli.on_datagram(0, &p2, t0)?;
  assert!(
    cli.stats().buffered <= 2_000,
    "session-wide recv_wnd exceeded: {}",
    cli.stats().buffered
  );

  // Client-initiated stream 1 finishes TX and RX, gets reclaimed, and must ignore late duplicates.
  let sid = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(sid, Bytes::from_static(b"req"))?;
  cli.finish_stream(sid)?;
  let mut req_pkt_li = Vec::new();
  cli.poll_transmit(t0, &mut |_, pkt| {
    req_pkt_li.push(pkt.to_vec());
    pkt.len()
  });
  for pkt in req_pkt_li {
    let _ = srv.on_datagram(0, &pkt, t0)?;
  }
  // Acknowledge TX of client stream 1.
  let mut srv_ack = Vec::new();
  srv.poll_transmit(t0 + Duration::from_millis(50), &mut |_, pkt| {
    srv_ack.push(pkt.to_vec());
    pkt.len()
  });
  for pkt in srv_ack {
    let _ = cli.on_datagram(0, &pkt, t0 + Duration::from_millis(50))?;
  }
  let resp = encode_data_pkt(
    conv,
    0,
    12,
    DataFrame {
      stream_id: sid,
      msg_seq: 0,
      frag_offset: 0,
      msg_len: 4,
      flags: FLAG_FIN,
      payload: Bytes::from_static(b"pong"),
    },
  )?;
  let _ = cli.on_datagram(0, &resp, t0 + Duration::from_millis(60))?;
  assert_eq!(drain_chunks(&mut cli), vec![(b"pong".to_vec(), true)]);
  let _ = cli.on_datagram(0, &resp, t0 + Duration::from_millis(70))?;
  assert!(
    drain_chunks(&mut cli).is_empty(),
    "reclaimed local bidi stream must not resurrect on stale duplicate"
  );
  OK
}

#[test]
fn high_rate_acks_sample_delivery_rate_and_clamped_sack_handles_max_len() -> Void {
  let t0 = Instant::now();
  let (mut cli, _) = establish_pair(t0)?;
  let sid = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(sid, Bytes::from(vec![b'x'; 24 * 1024]))?;
  cli.finish_stream(sid)?;
  let mut sent_cnt = 0usize;
  cli.poll_transmit(t0, &mut |_, pkt| {
    sent_cnt += 1;
    pkt.len()
  });
  assert!(sent_cnt > 6);

  let conv = cli.conv();
  // Send ACKs spaced 2 ms (< RATE_MIN_DT = 10 ms): cumulative elapsed crosses 10 ms on step 6.
  for path_id in 0..2usize {
    for step in 1..=7u32 {
      let ts = t0 + Duration::from_millis(u64::from(step) * 2);
      let mut ack = AckFrame::new(step, 1_000_000);
      if step == 7 {
        ack.push_sack(100, u16::MAX);
      }
      let mut buf = [0u8; 512];
      let hdr =
        Header::new(PacketKind::Ack, conv, step).with_slot(u8::try_from(path_id).unwrap_or(0));
      let n = encode_packet(&mut buf, &hdr, &[Inbound::Ctl(Frame::Ack(Box::new(ack)))])?;
      let _ = cli.on_datagram(path_id, &buf[..n], ts)?;
    }
  }
  assert!(
    cli.delivery_rate_bps() > 0,
    "sub-10ms ACKs must still accumulate delivery rate once >=10ms passes"
  );
  OK
}

#[test]
fn ordered_large_message_16mib_streaming_prefix_under_4mib_wnd() -> Void {
  let t0 = Instant::now();
  let cfg = MpConfig {
    recv_wnd_max: 4 * 1024 * 1024,
    max_wnd: 4 * 1024 * 1024,
    init_wnd: 4 * 1024 * 1024,
    ..Default::default()
  };
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![41100], t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![42100], t0)?;
  cli.add_path(0, test_addr(42100), t0)?;
  srv.add_path(0, test_addr(41100), t0)?;

  let mut to_srv = Vec::new();
  cli.poll_transmit(t0, &mut |_, buf| {
    to_srv.push(buf.to_vec());
    buf.len()
  });
  for pkt in to_srv {
    let _ = srv.on_datagram(0, &pkt, t0)?;
  }
  let mut to_cli = Vec::new();
  srv.poll_transmit(t0, &mut |_, buf| {
    to_cli.push(buf.to_vec());
    buf.len()
  });
  for pkt in to_cli {
    let _ = cli.on_datagram(0, &pkt, t0)?;
  }
  let conv = srv.conv();

  let total = 17 * 1024 * 1024usize;
  let total_u32 = u32::try_from(total)?;
  let seg_sz = 1400usize;
  let seg_cnt = total.div_ceil(seg_sz);
  let mut expect_hash: u64 = 0x9E37_79B9_7F4A_7C15;
  let mut got_hash: u64 = 0x9E37_79B9_7F4A_7C15;
  let mut got_len = 0usize;
  let mut got_fin = false;
  let mut max_buffered = 0u64;
  let mut pkt_seq = 1u32;

  let mut idx_order = Vec::with_capacity(seg_cnt);
  let mut base = 0usize;
  while base < seg_cnt {
    if base + 3 < seg_cnt {
      idx_order.extend_from_slice(&[base, base + 2, base + 1, base + 3]);
      base += 4;
    } else {
      idx_order.push(base);
      base += 1;
    }
  }

  for &idx in &idx_order {
    let off = idx * seg_sz;
    let end = (off + seg_sz).min(total);
    let len = end - off;
    let mut payload = vec![0u8; len];
    for (j, byte) in payload.iter_mut().enumerate() {
      let b = (((off + j).wrapping_mul(131)) ^ (off + j) >> 7) as u8;
      *byte = b;
    }
    let fin = end == total;
    let pkt = encode_data_pkt(
      conv,
      0,
      pkt_seq,
      DataFrame {
        stream_id: 1,
        msg_seq: 0,
        frag_offset: u32::try_from(off)?,
        msg_len: total_u32,
        flags: if fin { FLAG_FIN } else { 0 },
        payload: Bytes::from(payload),
      },
    )?;
    pkt_seq = pkt_seq.wrapping_add(1);
    let _ = srv.on_datagram(0, &pkt, t0)?;
    max_buffered = max_buffered.max(srv.stats().buffered);
    while let Some(chunk) = srv.poll_chunk() {
      got_len += chunk.data.len();
      for &b in chunk.data.as_ref() {
        got_hash = got_hash.wrapping_mul(1_099_511_628_211) ^ u64::from(b);
      }
      if chunk.fin {
        got_fin = true;
      }
    }
  }
  for pos in 0..total {
    let b = ((pos.wrapping_mul(131)) ^ (pos >> 7)) as u8;
    expect_hash = expect_hash.wrapping_mul(1_099_511_628_211) ^ u64::from(b);
  }
  assert_eq!(got_len, total);
  assert!(got_fin);
  assert_eq!(got_hash, expect_hash);
  assert!(
    max_buffered <= 4 * 1024 * 1024,
    "streaming prefix buffer exceeded 4 MiB ceiling: {max_buffered}"
  );
  assert!(
    max_buffered <= 16 * 1024,
    "expected bounded OOO streaming prefix under local swap: {max_buffered}"
  );
  OK
}

#[test]
fn hello_retransmit_reuses_original_wire_seq() -> Void {
  let t0 = Instant::now();
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![41012], t0)?;
  client.add_path(0, test_addr(42012), t0)?;

  let mut seq_li = Vec::new();
  client.poll_transmit(t0, &mut |_, pkt| {
    if let Ok(header) = Header::decode_slice(pkt)
      && header.kind == PacketKind::Hello
    {
      seq_li.push(header.pkt_seq);
    }
    pkt.len()
  });
  assert_eq!(seq_li.len(), 1, "first transmit must emit one Hello");

  let rtx_at = t0 + Duration::from_millis(400);
  client.poll_transmit(rtx_at, &mut |_, pkt| {
    if let Ok(header) = Header::decode_slice(pkt)
      && header.kind == PacketKind::Hello
    {
      seq_li.push(header.pkt_seq);
    }
    pkt.len()
  });
  assert_eq!(seq_li.len(), 2, "retransmit timer must emit a second Hello");
  assert_eq!(
    seq_li[0], seq_li[1],
    "Hello retransmit must reuse the original seq or the peer's una wedges"
  );
  OK
}

#[test]
fn retransmitted_hello_ack_with_fresh_seq_does_not_wedge_una() -> Void {
  let now = Instant::now();
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![41013], now)?;
  client.add_path(0, test_addr(42013), now)?;

  let mut hello = None;
  client.poll_transmit(now, &mut |_, pkt| {
    if let Ok(header) = Header::decode_slice(pkt) {
      let mut rd = Reader::new(&pkt[HEADER_LEN..]);
      if let Ok(Frame::Hello(frame)) = Frame::decode(header.kind, &mut rd) {
        hello = Some(frame);
      }
    }
    pkt.len()
  });
  let hello = hello.expect("client must emit Hello");

  let conv = 0x1234_5678;
  let ack = HelloAck {
    nonce: [0x22; 16],
    nonce_echo: hello.nonce,
    conv_id: conv,
    port_li: vec![42013],
    caps: 0,
    mtu: 1400,
    init_wnd: 1 << 20,
    cc_mode: CongestionMode::Highspeed,
  };
  let mut wire = vec![0u8; 512];
  let len = {
    let mut w = Writer::new(&mut wire);
    Header::new(PacketKind::HelloAck, conv, 1).encode(&mut w)?;
    Frame::HelloAck(Box::new(ack)).encode(&mut w)?;
    w.position()
  };
  client.on_datagram(0, &wire[..len], now)?;
  assert!(
    client.is_active(),
    "HelloAck seq=1 must establish the session"
  );

  // Server's first DATA packet uses the next wire seq; if the skipped seq=0
  // left `una` below 2 the block would stay buffered forever.
  let df = DataFrame {
    stream_id: 1,
    msg_seq: 0,
    frag_offset: 0,
    msg_len: 4,
    flags: 0,
    payload: Bytes::from_static(b"ping"),
  };
  let pkt = encode_data_pkt(conv, 0, 2, df)?;
  client.on_datagram(0, &pkt, now)?;
  assert_eq!(
    drain_chunks(&mut client),
    vec![(b"ping".to_vec(), false)],
    "DATA after a repaired handshake gap must be delivered"
  );
  OK
}

#[test]
fn known_peer_lru_evicts_oldest_and_refreshes_recent() -> Void {
  let now = Instant::now();
  let cfg = MpConfig {
    path_max: 1,
    ..MpConfig::default()
  };
  let mut session = MpSession::new(Role::Client, cfg, vec![41000], now)?;
  for port in 1..=20u16 {
    session.register_peer_addr(test_addr(port));
  }
  assert!(session.is_known_peer(test_addr(20)));
  assert!(
    !session.is_known_peer(test_addr(1)),
    "the least recently used peer must be evicted once the cap is reached"
  );

  session.register_peer_addr(test_addr(20));
  session.register_peer_addr(test_addr(21));
  assert!(
    session.is_known_peer(test_addr(20)),
    "re-registering a peer must refresh its LRU position"
  );
  OK
}
