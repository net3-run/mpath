//! Regression tests for strictly at-most-once stream delivery across
//! single-fragment and multi-fragment duplicates on ordered and unordered streams.

use std::time::Instant;

use aok::{OK, Void};
use bytes::Bytes;
use mpath_core::{
  MpConfig, MpSession, Role,
  wire::{DataFrame, FLAG_FIN, FLAG_UNORDERED_OK, Frame, Header, PacketKind, encode_packet},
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
  let header = Header::new(PacketKind::Data, conv, pkt_seq, 100).with_slot(path_slot);
  let len = encode_packet(&mut buf, &header, &[Frame::Data(df)])?;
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
