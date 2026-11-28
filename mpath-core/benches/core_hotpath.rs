//! Criterion benchmarks for the wire codecs and the session hot path.
//!
//! Three measurements:
//! - `ack_frame_encode_decode`: SACK-heavy `AckFrame` encode/decode round trip.
//! - `data_header_encode_decode`: header plus 1300-byte `DataFrame` round trip.
//! - `session_tx_rx_loopback_1k_pkts`: 1.3 MB through an in-memory session pair.

use std::{
  hint::black_box,
  time::{Duration, Instant},
};

use bytes::{Bytes, BytesMut};
use criterion::{BatchSize, Criterion, Throughput, criterion_group, criterion_main};
use mpath_codec::{Reader, Writer};
use mpath_core::{
  MpConfig, MpSession, Role, StreamClass, TxSink,
  wire::{AckFrame, DataFrame, Header, PacketKind},
};
use mpath_link::{LinkAddr, LinkKind};

/// Virtual clock step between loopback exchange rounds.
const STEP: Duration = Duration::from_millis(1);
/// Application payload queued per iteration: 1000 full-MTU packets.
const ITER_BYTE: usize = 1_000 * 1_300;
/// Largest pre-allocated message slice handed to `queue_send`.
const SLICE_BYTE: usize = 64 * 1024;
/// Rounds allowed for one iteration before the drain is declared stalled.
const ROUND_MAX: u32 = 10_000;
/// Handshake rounds allowed before the control exchange is declared stalled.
const HANDSHAKE_ROUND_MAX: u32 = 256;
const CLIENT_PORT: u16 = 40001;
const SERVER_PORT: u16 = 40002;

fn bench_wire(c: &mut Criterion) {
  let mut group = c.benchmark_group("wire");

  let mut ack = AckFrame::new(1000, 250);
  for idx in 0..8u32 {
    ack.push_sack(1_001 + idx * 4, 3);
  }
  ack.gap_bitmap = 0xAA55_0F0F_1122_3344;
  let mut ack_buf = [0u8; 128];
  let mut decoded = AckFrame::new(0, 0);
  group.bench_function("ack_frame_encode_decode", |b| {
    b.iter(|| {
      let len = {
        let mut writer = Writer::new(&mut ack_buf);
        ack
          .encode(&mut writer)
          .expect("ack frame must encode into the scratch buffer");
        writer.position()
      };
      let mut reader = Reader::new(&ack_buf[..len]);
      decoded
        .decode_into(&mut reader)
        .expect("ack frame must decode");
      black_box(&decoded);
    });
  });

  let head = Header::new(PacketKind::Data, 0x1234_5678, 42);
  let frame = DataFrame {
    stream_id: 1,
    msg_seq: 1,
    frag_offset: 0,
    msg_len: 1_300,
    flags: 0,
    payload: Bytes::from(vec![0xA5u8; 1_300]),
  };
  let mut data_buf = [0u8; 1500];
  group.throughput(Throughput::Bytes(1300));
  group.bench_function("data_header_encode_decode", |b| {
    b.iter(|| {
      let len = {
        let mut writer = Writer::new(&mut data_buf);
        head
          .encode(&mut writer)
          .expect("data header must encode into the scratch buffer");
        frame
          .encode(&mut writer)
          .expect("data frame must encode into the scratch buffer");
        writer.position()
      };
      let mut reader = Reader::new(&data_buf[..len]);
      let decoded_head = Header::decode(&mut reader).expect("data header must decode");
      let decoded_data = DataFrame::decode(&mut reader).expect("data frame must decode");
      black_box((decoded_head, decoded_data));
    });
  });

  group.finish();
}

fn bench_session(c: &mut Criterion) {
  let mut group = c.benchmark_group("session");
  group.throughput(Throughput::Elements(1000));

  let msg: Vec<Bytes> = (0..ITER_BYTE)
    .step_by(SLICE_BYTE)
    .map(|offset| Bytes::from(vec![0xA5u8; SLICE_BYTE.min(ITER_BYTE - offset)]))
    .collect();

  let mut now = Instant::now();
  let cli_addr = loopback_addr(CLIENT_PORT);
  let srv_addr = loopback_addr(SERVER_PORT);
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![CLIENT_PORT], now)
    .expect("client session must initialize");
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![SERVER_PORT], now)
    .expect("server session must initialize");
  cli
    .add_path(0, srv_addr, now)
    .expect("client path must register");
  srv
    .add_path(0, cli_addr, now)
    .expect("server path must register");

  let mut wire: Vec<Vec<u8>> = Vec::with_capacity(256);
  for _ in 0..HANDSHAKE_ROUND_MAX {
    now += STEP;
    pump(&mut cli, &mut srv, &mut wire, now);
    pump(&mut srv, &mut cli, &mut wire, now);
    if cli.is_active() && srv.is_active() {
      break;
    }
  }
  assert!(
    cli.is_active() && srv.is_active(),
    "handshake must complete before the measured loop"
  );

  group.bench_function("tx_rx_loopback_1k_pkts", |b| {
    b.iter(|| {
      let stream = cli.open_stream(StreamClass::Highspeed, true);
      for data in &msg {
        cli
          .queue_send(stream, data.clone())
          .expect("stream must accept queued payload");
      }
      cli
        .finish_stream(stream)
        .expect("stream must accept the FIN request");

      let mut fin = false;
      let mut round = 0u32;
      loop {
        round += 1;
        assert!(round <= ROUND_MAX, "loopback transfer must drain");
        now += STEP;
        pump(&mut cli, &mut srv, &mut wire, now);
        pump(&mut srv, &mut cli, &mut wire, now);
        while let Some(chunk) = srv.poll_chunk() {
          fin |= chunk.fin;
        }
        if fin && cli.stats().inflight == 0 {
          break;
        }
      }
      black_box(round);
    });
  });

  group.finish();

  let mut loss_group = c.benchmark_group("session_4path_loss");
  loss_group.throughput(Throughput::Bytes(ITER_BYTE as u64));
  let mut cli4 = MpSession::new(
    Role::Client,
    MpConfig::default(),
    vec![40010, 40011, 40012, 40013],
    now,
  )
  .expect("4-path client init");
  let mut srv4 = MpSession::new(
    Role::Server,
    MpConfig::default(),
    vec![40020, 40021, 40022, 40023],
    now,
  )
  .expect("4-path server init");
  for idx in 0..4u16 {
    cli4
      .add_path(idx, loopback_addr(40020 + idx), now)
      .expect("client 4-path register");
    srv4
      .add_path(idx, loopback_addr(40010 + idx), now)
      .expect("server 4-path register");
  }
  let mut sink = BenchSink::new(512);
  let mut rx_arena = BytesMut::with_capacity(4 * 1024 * 1024);
  for _ in 0..HANDSHAKE_ROUND_MAX {
    now += STEP;
    pump_sink(
      &mut cli4,
      &mut srv4,
      &mut sink,
      &mut rx_arena,
      now,
      0,
      &mut 0,
    );
    pump_sink(
      &mut srv4,
      &mut cli4,
      &mut sink,
      &mut rx_arena,
      now,
      0,
      &mut 0,
    );
    if cli4.is_active() && srv4.is_active() {
      break;
    }
  }
  assert!(cli4.is_active() && srv4.is_active());

  loss_group.bench_function("tx_rx_4path_5pct_loss_sack", |b| {
    let mut seq_counter = 0usize;
    b.iter(|| {
      let stream = cli4.open_stream(StreamClass::Highspeed, true);
      for data in &msg {
        cli4.queue_send(stream, data.clone()).expect("queue_send");
      }
      cli4.finish_stream(stream).expect("finish_stream");
      let mut fin = false;
      let mut round = 0u32;
      loop {
        round += 1;
        assert!(round <= ROUND_MAX, "4-path loss transfer must drain");
        now += STEP;
        pump_sink(
          &mut cli4,
          &mut srv4,
          &mut sink,
          &mut rx_arena,
          now,
          20,
          &mut seq_counter,
        );
        pump_sink(
          &mut srv4,
          &mut cli4,
          &mut sink,
          &mut rx_arena,
          now,
          20,
          &mut seq_counter,
        );
        while let Some(chunk) = srv4.poll_chunk() {
          fin |= chunk.fin;
        }
        if fin && cli4.stats().inflight == 0 {
          break;
        }
      }
      black_box(round);
    });
  });
  loss_group.finish();

  let mut ooo_group = c.benchmark_group("reassemble");
  const ONE_MIB: usize = 1024 * 1024;
  const FRAG_SZ: usize = 1300;
  ooo_group.throughput(Throughput::Bytes(ONE_MIB as u64));
  let frag_cnt = ONE_MIB.div_ceil(FRAG_SZ);
  let payload_src = Bytes::from(vec![0x3Cu8; ONE_MIB]);
  // Generate fragment index sequence in 4-way interleaved out-of-order pattern (offset parity buckets).
  let mut order: Vec<usize> = Vec::with_capacity(frag_cnt);
  for stride in [3usize, 1, 2, 0] {
    let mut idx = stride;
    while idx < frag_cnt {
      order.push(idx);
      idx += 4;
    }
  }
  ooo_group.bench_function("reassemble_1mib_block_ooo", |b| {
    let mut enc_buf = [0u8; 1500];
    b.iter_batched(
      || {
        let mut cli_r = MpSession::new(Role::Client, MpConfig::default(), vec![40031], now)
          .expect("client reassemble init");
        let mut srv_r = MpSession::new(Role::Server, MpConfig::default(), vec![40030], now)
          .expect("server reassemble init");
        cli_r
          .add_path(0, loopback_addr(40030), now)
          .expect("cli add_path");
        srv_r
          .add_path(0, loopback_addr(40031), now)
          .expect("srv add_path");
        let mut handshake_wire = Vec::new();
        for _ in 0..HANDSHAKE_ROUND_MAX {
          pump(&mut cli_r, &mut srv_r, &mut handshake_wire, now);
          pump(&mut srv_r, &mut cli_r, &mut handshake_wire, now);
          if cli_r.is_active() && srv_r.is_active() {
            break;
          }
        }
        assert!(srv_r.is_active(), "reassemble server session must activate");
        let conv = srv_r.conv();
        let mut pkt_li: Vec<Bytes> = Vec::with_capacity(frag_cnt);
        for (wire_seq, &frag_idx) in order.iter().enumerate() {
          let off = frag_idx * FRAG_SZ;
          let end = (off + FRAG_SZ).min(ONE_MIB);
          let is_last = frag_idx + 1 == frag_cnt;
          let hdr = Header::new(PacketKind::Data, conv, (wire_seq + 10) as u32).with_slot(0);
          let df = DataFrame {
            stream_id: 1,
            msg_seq: 0,
            frag_offset: off as u32,
            msg_len: ONE_MIB as u32,
            flags: u8::from(is_last),
            payload: payload_src.slice(off..end),
          };
          let pos = {
            let mut w = Writer::new(&mut enc_buf);
            hdr.encode(&mut w).expect("hdr encode");
            w.u8(PacketKind::Data.to_u8()).expect("tag encode");
            df.encode(&mut w).expect("df encode");
            w.position()
          };
          pkt_li.push(Bytes::copy_from_slice(&enc_buf[..pos]));
        }
        (srv_r, pkt_li)
      },
      |(mut sess, pkt_li)| {
        for pkt in pkt_li {
          let _ = sess.on_datagram_bytes(0, pkt, now);
        }
        let mut total = 0usize;
        while let Some(c) = sess.poll_chunk() {
          total += c.data.len();
        }
        assert_eq!(total, ONE_MIB);
        black_box(total)
      },
      BatchSize::SmallInput,
    );
  });
  ooo_group.finish();
}

struct BenchSink {
  slot_li: Vec<Vec<u8>>,
  meta_li: Vec<(usize, usize)>,
  cnt: usize,
}

impl BenchSink {
  fn new(n: usize) -> Self {
    Self {
      slot_li: (0..n).map(|_| vec![0u8; 2048]).collect(),
      meta_li: vec![(0, 0); n],
      cnt: 0,
    }
  }

  fn reset(&mut self) {
    self.cnt = 0;
  }
}

impl TxSink for BenchSink {
  fn acquire(&mut self, _path_id: usize, cap: usize) -> Option<&mut [u8]> {
    let s = self.slot_li.get_mut(self.cnt)?;
    if s.len() < cap {
      return None;
    }
    Some(&mut s[..cap])
  }

  fn commit(&mut self, path_id: usize, len: usize) -> bool {
    self.meta_li[self.cnt] = (path_id, len);
    self.cnt += 1;
    true
  }
}

fn pump_sink(
  src: &mut MpSession,
  dst: &mut MpSession,
  sink: &mut BenchSink,
  rx_arena: &mut BytesMut,
  now: Instant,
  drop_every: usize,
  seq_counter: &mut usize,
) {
  sink.reset();
  src.poll_transmit_into(now, sink);
  for (slot, &(path_id, len)) in sink.slot_li.iter().zip(&sink.meta_li).take(sink.cnt) {
    *seq_counter += 1;
    if drop_every > 0 && (*seq_counter).is_multiple_of(drop_every) {
      continue;
    }
    rx_arena.extend_from_slice(&slot[..len]);
    let frozen = rx_arena.split().freeze();
    let _ = dst.on_datagram_bytes(path_id, frozen, now);
  }
}

/// Builds a loopback IPv4 UDP address on `port`.
fn loopback_addr(port: u16) -> LinkAddr {
  let mut addr = LinkAddr::unspec(LinkKind::UdpV4);
  addr.ip[12..16].copy_from_slice(&[127, 0, 0, 1]);
  addr.port_hint = port;
  addr
}

/// Delivers every datagram `src` emits into `dst` over the single loopback path,
/// reusing the staging buffers in `wire` so the measured loop allocates nothing.
fn pump(src: &mut MpSession, dst: &mut MpSession, wire: &mut Vec<Vec<u8>>, now: Instant) {
  let mut emitted = 0usize;
  src.poll_transmit(now, &mut |_, buf| {
    if emitted == wire.len() {
      wire.push(Vec::with_capacity(2048));
    }
    let slot = &mut wire[emitted];
    slot.clear();
    slot.extend_from_slice(buf);
    emitted += 1;
    buf.len()
  });
  for pkt in wire.iter().take(emitted) {
    let _ = dst.on_datagram(0, pkt, now);
  }
}

criterion_group!(hotpath, bench_wire, bench_session);
criterion_main!(hotpath);
