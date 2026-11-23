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

use bytes::Bytes;
use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use mpath_codec::{Reader, Writer};
use mpath_core::{
  MpConfig, MpSession, Role, StreamClass,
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

  let mut ack = AckFrame::new(1000, 123_456, 250);
  for idx in 0..8u32 {
    ack.push_sack(1_001 + idx * 4, 3);
  }
  ack.gap_bitmap = 0xAA55_0F0F_1122_3344;
  let mut ack_buf = [0u8; 128];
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
      black_box(AckFrame::decode(&mut reader).expect("ack frame must decode"));
    });
  });

  let head = Header::new(PacketKind::Data, 0x1234_5678, 42, 999_000);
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
