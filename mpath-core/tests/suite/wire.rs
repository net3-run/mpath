//! Wire codec roundtrips plus malformed/truncated bounds fuzzing.

use std::mem;

use aok::{OK, Void};
use bytes::Bytes;
use mpath_cc::CongestionMode;
use mpath_codec::{Reader, Writer};
use mpath_core::wire::{
  AckFrame, CloseReason, DataFrame, Frame, HEADER_LEN, Header, Hello, HelloAck, PacketKind,
  PathProbe, SACK_MAX, SLOT_SELF, SkipSeq, VER_MASK, VER_VALUE, decode_frames, decode_one,
  encode_packet, seq_ahead, varint::VARINT_MAX,
};
use mpath_link::{LinkAddr, LinkKind};

fn round_header() -> Void {
  let header = Header {
    flags: 0x1,
    kind: PacketKind::Data,
    path_slot: 3,
    conv_id: 0x1234_5678,
    pkt_seq: 0xdead_beef,
  };
  let mut buf = [0u8; HEADER_LEN];
  let mut w = Writer::new(&mut buf);
  header.encode(&mut w)?;
  assert_eq!(w.position(), HEADER_LEN);
  assert_eq!(buf[0] & VER_MASK, VER_VALUE);
  let mut r = Reader::new(&buf);
  let back = Header::decode(&mut r)?;
  assert_eq!(back, header);
  OK
}

fn round_frames() -> Void {
  let frame_li = vec![
    Frame::Hello(Hello {
      nonce: [7; 16],
      port_li: vec![40001, 40002, 40003],
      caps: 0x3,
      mtu: 1452,
      init_wnd: 1 << 20,
      cc_mode: CongestionMode::Highspeed,
    }),
    Frame::HelloAck(Box::new(HelloAck {
      nonce: [9; 16],
      nonce_echo: [7; 16],
      conv_id: 42,
      port_li: vec![50001],
      caps: 0x1,
      mtu: 1340,
      init_wnd: 4 << 20,
      cc_mode: CongestionMode::Smooth,
    })),
    Frame::Data(DataFrame {
      stream_id: 3,
      msg_seq: 17,
      frag_offset: 4096,
      msg_len: 8192,
      flags: 0x5,
      payload: Bytes::from_static(b"payload-bytes-0123456789"),
    }),
    Frame::Ack(Box::new({
      let mut ack = AckFrame::new(100, 900);
      ack.target_slot = 2;
      ack.mark_gap(100);
      ack.mark_gap(104);
      ack.push_sack(101, 3);
      ack.push_sack(105, 2);
      ack.push_nack(103);
      ack.push_nack(107);
      ack.wnd_bytes = 12_345_678;
      ack
    })),
    Frame::PathProbe(PathProbe {
      token: 0x1122_3344_5566_7788,
      pad_len: 17,
    }),
    Frame::PathProbeAck(0x9988_7766_5544_3322),
    Frame::WindowUpdate(8 << 20),
    Frame::Ping(0x00ca_fe00),
    Frame::Close(CloseReason::Conv),
    Frame::ObservedAddr({
      let mut addr = LinkAddr::unspec(LinkKind::UdpV4);
      addr.ip[12..16].copy_from_slice(&[203, 0, 113, 9]);
      addr.port_hint = 54321;
      addr
    }),
  ];
  for frame in &frame_li {
    let mut buf = [0u8; 512];
    let mut w = Writer::new(&mut buf);
    frame.encode(&mut w)?;
    let len = w.position();
    // Each frame is a single-frame body of its own packet kind.
    let Some(kind) = PacketKind::from_u8(frame.tag()) else {
      return aok::err!("unknown frame tag");
    };
    let back = decode_one(kind, &buf[..len])?;
    assert_eq!(&back, frame);
  }
  OK
}

fn decode_matches_kind() -> Void {
  let mut buf = [0u8; 64];
  let mut w = Writer::new(&mut buf);
  Frame::Ping(0x1234).encode(&mut w)?;
  let len = w.position();
  let mut r = Reader::new(&buf[..len]);
  assert!(Frame::decode(PacketKind::Ack, &mut r).is_err());
  let mut r = Reader::new(&buf[..len]);
  assert!(matches!(
    Frame::decode(PacketKind::Ping, &mut r)?,
    Frame::Ping(0x1234)
  ));
  OK
}

fn frames_coalesce_in_one_datagram() -> Void {
  // One datagram leads with its header kind and may piggyback acks and skips after.
  let header = Header::new(PacketKind::Data, 7, 1);
  let mut ack = AckFrame::new(9, 2);
  ack.push_sack(10, 2);
  let frame_li = vec![
    Frame::Data(DataFrame {
      stream_id: 1,
      msg_seq: 0,
      frag_offset: 0,
      msg_len: 8,
      flags: 0,
      payload: Bytes::from_static(b"aaaaaaaa"),
    }),
    Frame::Ack(Box::new(ack)),
    Frame::SkipSeq(SkipSeq { slot: 2, seq: 99 }),
  ];
  let mut buf = [0u8; 256];
  let len = encode_packet(&mut buf, &header, &frame_li)?;
  assert_eq!(buf[0] & VER_MASK, VER_VALUE);
  // Frames start after the fixed header.
  let mut r = Reader::new(&buf[HEADER_LEN..len]);
  let mut back = Vec::new();
  decode_frames(PacketKind::Data, &mut r, &mut back)?;
  assert_eq!(back, frame_li);
  OK
}

fn malformed_bounds() -> Void {
  let mut buf = [0u8; 128];
  let full = {
    let mut w = Writer::new(&mut buf);
    let header = Header::new(PacketKind::Ack, 9, 2);
    header.encode(&mut w)?;
    let mut ack = AckFrame::new(10, 2);
    ack.push_sack(11, 1);
    ack.push_nack(5);
    ack.encode(&mut w)?;
    let pos = w.position();
    buf[..pos].to_vec()
  };

  // Every truncation of a valid packet must fail cleanly, never panic.
  for cut in 0..full.len() {
    let mut r = Reader::new(&full[..cut]);
    let _ = Header::decode(&mut r);
  }

  // Wrong magic nibble.
  let mut bad = full.clone();
  bad[0] = 0x81;
  let mut r = Reader::new(&bad);
  assert!(Header::decode(&mut r).is_err());

  // Reserved encryption bit is rejected on plaintext peers.
  let mut bad = full.clone();
  bad[0] |= 0x4;
  let mut r = Reader::new(&bad);
  assert!(Header::decode(&mut r).is_err());

  // Unknown packet kind.
  let mut bad = full.clone();
  bad[1] = 0xFB;
  let mut r = Reader::new(&bad);
  assert!(Header::decode(&mut r).is_err());

  // Out-of-range close reason.
  let mut buf = [0u8; 8];
  let mut w = Writer::new(&mut buf);
  w.u8(9)?;
  w.u8(200)?;
  let mut r = Reader::new(&buf[..2]);
  assert!(Frame::decode(PacketKind::Close, &mut r).is_err());

  // Ack count fields above the carried entries: counts larger than the
  // declared caps must be rejected, not read out of bounds.
  let mut buf = [0u8; 8];
  {
    let mut w = Writer::new(&mut buf);
    w.u32_be(1)?;
    w.u8((SACK_MAX + 1) as u8)?;
  }
  let mut r = Reader::new(&buf[..5]);
  assert!(AckFrame::decode(&mut r).is_err());

  // Deterministic fuzz: random bytes never panic the decoder.
  let mut seed = 0x9E37_79B9_7F4A_7C15u64;
  for _ in 0..2_000 {
    seed = seed
      .wrapping_mul(6_364_136_223_846_793_005)
      .wrapping_add(1_442_695_040_888_963_407);
    let mut junk = [0u8; 64];
    for b in &mut junk {
      let rot = (usize::from(*b) % 8) as u32;
      *b = (seed >> (rot * 8)) as u8;
    }
    let n = usize::try_from(seed % 64).unwrap_or(0);
    let mut r = Reader::new(&junk[..n]);
    let _ = Header::decode(&mut r);
    let _ = AckFrame::decode(&mut r);
    let _ = Hello::decode(&mut r);
    let _ = HelloAck::decode(&mut r);
    let _ = DataFrame::decode(&mut r);
    let _ = PathProbe::decode(&mut r);
  }
  OK
}

fn data_flags_layout() -> Void {
  let mut buf = [0u8; 64];
  let frame = DataFrame {
    stream_id: u32::MAX,
    msg_seq: u32::MAX,
    frag_offset: u32::MAX - 2,
    msg_len: u32::MAX,
    flags: 0x7,
    payload: Bytes::from_static(b"xy"),
  };
  let len = {
    let mut w = Writer::new(&mut buf);
    frame.encode(&mut w)?;
    let pos = w.position();
    assert_eq!(pos, 4 + 4 + 4 + 4 + 2 + 1 + 2);
    pos
  };
  let mut r = Reader::new(&buf[..len]);
  let back = DataFrame::decode(&mut r)?;
  assert!(back.fin() && back.unordered_ok());
  assert_eq!(back.total(), u32::MAX);
  OK
}

fn ack_roundtrip_extremes() -> Void {
  let mut ack = AckFrame::new(u32::MAX, u32::MAX);
  for i in 0..SACK_MAX {
    ack.push_sack(u32::MAX - i as u32, u16::MAX);
  }
  for i in 0..8u32 {
    ack.push_nack(u32::MAX - i);
  }
  ack.target_slot = 7;
  ack.gap_bitmap = u64::MAX;
  ack.wnd_bytes = VARINT_MAX;
  let mut buf = [0u8; 4096];
  let len = {
    let mut w = Writer::new(&mut buf);
    ack.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = AckFrame::decode(&mut r)?;
  assert_eq!(back, ack);
  let gaps: Vec<u32> = back.iter_gap().take(4).collect();
  assert_eq!(gaps, vec![u32::MAX, 0, 1, 2]);
  assert_eq!(back.iter_gap().count(), 64);
  // Overflow pushes are silently dropped.
  let mut full = AckFrame::new(0, 0);
  assert_eq!(full.target_slot, SLOT_SELF);
  assert!(!full.mark_gap(64));
  assert!(full.mark_gap(63));
  for _ in 0..(SACK_MAX + 4) {
    full.push_sack(1, 1);
  }
  assert_eq!(full.sack_li.len(), SACK_MAX);
  OK
}

fn hello_codec_bounds() -> Void {
  // Port-count byte above the cap must be rejected.
  let mut buf = [0u8; 128];
  let mut w = Writer::new(&mut buf);
  w.buf(&[0u8; 16])?;
  w.u8(200)?;
  let mut r = Reader::new(&buf[..17]);
  assert!(Hello::decode(&mut r).is_err());
  let mut r = Reader::new(&buf[..17]);
  assert!(HelloAck::decode(&mut r).is_err());
  // Duration fields ride the micro codec of net3-cc configs only; smoke the
  // seq ring helper.
  assert!(seq_ahead(0, u32::MAX));
  assert!(!seq_ahead(u32::MAX, 0));
  assert!(!seq_ahead(5, 5));
  OK
}

#[test]
fn wire_header_roundtrip() -> Void {
  round_header()
}

#[test]
fn wire_frames_roundtrip() -> Void {
  round_frames()
}

#[test]
fn wire_decode_matches_kind() -> Void {
  decode_matches_kind()
}

#[test]
fn wire_frames_coalesce() -> Void {
  frames_coalesce_in_one_datagram()
}

#[test]
fn wire_malformed_bounds() -> Void {
  malformed_bounds()
}

#[test]
fn wire_data_flags() -> Void {
  data_flags_layout()
}

#[test]
fn wire_ack_extremes() -> Void {
  ack_roundtrip_extremes()
}

#[test]
fn wire_hello_bounds() -> Void {
  hello_codec_bounds()
}

#[test]
fn wire_header_decode_slice_works() -> Void {
  let header = Header {
    flags: 0x1,
    kind: PacketKind::ObservedAddr,
    path_slot: 5,
    conv_id: 0x4242_4242,
    pkt_seq: 9,
  };
  let mut buf = [0u8; HEADER_LEN + 4];
  let mut w = Writer::new(&mut buf);
  header.encode(&mut w)?;
  assert_eq!(Header::decode_slice(&buf)?, header);
  buf[0] = 0x10;
  assert!(Header::decode_slice(&buf).is_err());
  OK
}

#[test]
fn seq_wraparound_u32_boundary_ack_and_fec() -> Void {
  use mpath_core::fec::{FecDecoder, FecEncoder, FecParityFrame};

  assert!(seq_ahead(0, u32::MAX));
  assert!(seq_ahead(3, u32::MAX - 2));
  assert!(!seq_ahead(u32::MAX - 2, 3));

  let mut hdr_buf = [0u8; HEADER_LEN + 8];
  for seq in [u32::MAX - 1, u32::MAX, 0, 1] {
    let hdr = Header::new(PacketKind::Data, 0xCAFE_BABE, seq).with_slot(2);
    let n = {
      let mut w = Writer::new(&mut hdr_buf);
      hdr.encode(&mut w)?;
      w.position()
    };
    let back = Header::decode_slice(&hdr_buf[..n])?;
    assert_eq!(back.pkt_seq, seq);
  }

  let mut ack = AckFrame::new(u32::MAX - 2, 500);
  assert!(ack.mark_gap(u32::MAX - 1));
  assert!(ack.mark_gap(0));
  assert!(ack.mark_gap(2));
  let mut ack_buf = [0u8; 128];
  let ack_len = {
    let mut w = Writer::new(&mut ack_buf);
    ack.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&ack_buf[..ack_len]);
  let decoded = AckFrame::decode(&mut r)?;
  let gap_li: Vec<u32> = decoded.iter_gap().collect();
  assert_eq!(gap_li, vec![u32::MAX - 1, 0, 2]);

  // FEC group straddling u32::MAX -> 0 recovers missing packets across wraparound.
  let mut enc = FecEncoder::new(4, 2);
  let mut dec = FecDecoder::new();
  let mut rec = Vec::new();
  let src_li: Vec<(u32, Vec<u8>)> = (0..4u32)
    .map(|off| {
      let seq = (u32::MAX - 1).wrapping_add(off);
      let body = vec![(off as u8).wrapping_mul(37).wrapping_add(11); 256];
      enc.push_data(seq, &body);
      (seq, body)
    })
    .collect();
  let mut parity_li: [Option<FecParityFrame>; 2] = [None, None];
  assert_eq!(enc.flush(&mut parity_li), 2);
  // Deliver seq u32::MAX - 1 and 2; drop u32::MAX and 0 across the wraparound boundary.
  dec.on_data_pkt(src_li[0].0, &src_li[0].1, &mut rec);
  dec.on_data_pkt(src_li[3].0, &src_li[3].1, &mut rec);
  for parity in parity_li.into_iter().flatten() {
    dec.on_parity(&parity, &mut rec);
  }
  assert_eq!(rec.len(), 2);
  assert_eq!(rec[0].0, u32::MAX);
  assert_eq!(rec[0].1.as_ref(), src_li[1].1.as_slice());
  assert_eq!(rec[1].0, 0);
  assert_eq!(rec[1].1.as_ref(), src_li[2].1.as_slice());
  OK
}

#[test]
fn ack_trim_keeps_frame_within_path_mtu() -> Void {
  let mut ack = AckFrame::new(0, 0);
  for idx in 0..250u32 {
    ack.push_sack(idx * 100_000, 60_000);
  }
  let budget = 1351 - HEADER_LEN - 1;
  assert!(
    ack.encoded_len() > budget,
    "test setup must overflow a 1351-byte path, got {} bytes",
    ack.encoded_len()
  );
  assert!(ack.trim_sack_to_fit(budget));
  assert!(ack.encoded_len() <= budget);
  assert!(!ack.sack_li.is_empty(), "must keep at least one SACK range");
  OK
}

#[test]
fn ack_carries_cumulative_fec_recovered_cnt() -> Void {
  let mut ack = AckFrame::new(42, 7);
  ack.fec_recovered_cnt = 0x1_2345;
  let mut buf = [0u8; 256];
  let len = {
    let mut w = Writer::new(&mut buf);
    ack.encode(&mut w)?;
    w.position()
  };
  assert_eq!(len, ack.encoded_len());
  let back = AckFrame::decode(&mut Reader::new(&buf[..len]))?;
  assert_eq!(back.fec_recovered_cnt, ack.fec_recovered_cnt);
  assert_eq!(back.una, ack.una);

  // The counter must be budgeted by `trim_sack_to_fit`, otherwise a full ACK
  // silently overflows the path MTU once FEC feedback is enabled.
  let mut full = AckFrame::new(0, 0);
  full.fec_recovered_cnt = VARINT_MAX;
  full.wnd_bytes = VARINT_MAX;
  for idx in 0..SACK_MAX {
    full.push_sack(idx as u32 * 10, 5);
  }
  let budget = HEADER_LEN + 1 + 80;
  assert!(full.trim_sack_to_fit(budget));
  assert!(
    full.encoded_len() <= budget,
    "FEC counter escaped the budget"
  );
  OK
}

#[test]
fn ack_frame_stays_out_of_the_hot_path_copy_budget() {
  // SACK ranges live behind one Vec; moving an ACK must never copy 1.5 KiB.
  assert!(
    mem::size_of::<AckFrame>() <= 128,
    "AckFrame grew to {} bytes",
    mem::size_of::<AckFrame>()
  );
}

#[test]
fn frame_layout_keeps_fec_parity_off_the_value() {
  // The 104 B parity symbol is boxed; `DataFrame` (56 B) sets the 64 B floor
  // because its payload `Bytes` must stay inline on the per-packet hot path.
  assert!(
    mem::size_of::<Frame>() <= 64,
    "Frame grew to {} bytes",
    mem::size_of::<Frame>()
  );
  assert!(
    mem::size_of::<Frame>() <= mem::size_of::<DataFrame>() + 8,
    "unexpected enum padding beyond the largest inline variant"
  );
}
