//! Bounded-memory invariant: a long, lossy and reordered multipath transfer
//! drains completely and releases every retained flight, reinjection, send
//! queue, and receive reassembly resource.

use std::{
  collections::VecDeque,
  mem,
  time::{Duration, Instant},
};

use aok::{OK, Void};
use bytes::Bytes;
use ctor::ctor;
use ihash::HashMap;
use log_init::init;
use mpath_core::{Chunk, MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkAddr, LinkCaps, LinkKind};

/// Virtual clock step used for every TX/RX round.
const STEP: Duration = Duration::from_millis(1);
/// One-way propagation delay of the simulated channel.
const PROP: Duration = Duration::from_millis(10);
/// Extra ticks applied to reordered datagrams.
const REORDER_TICK: u64 = 2;
/// Random drop probability, parts per million.
const DROP_PPM: u32 = 50_000;
/// Reorder probability, parts per million.
const REORDER_PPM: u32 = 100_000;
/// Hard cap on simulated rounds, keeping a stalled scenario finite.
const ROUND_MAX: u32 = 120_000;
/// Minimum TX/RX rounds the scenario must exercise.
const ROUND_MIN: u32 = 2_000;
/// Minimum client-to-server data datagrams.
const DATA_PKT_MIN: u64 = 3_000;
/// Multi-chunk stream shape: four streams, ten 128 KiB messages each.
const STREAM_TOTAL: u32 = 4;
const MSG_PER_STREAM: u32 = 10;
const MSG_BYTE: usize = 128 * 1024;
/// Data packet kind byte in the wire header.
const PKT_DATA: u8 = 3;
/// Advertised receive window that spreads a transfer across many rounds.
const PEER_WND_BYTE: u64 = 16 * 1024;
/// Small server reply queued per exchange round.
const REPLY_BYTE: usize = 64;

const CLIENT_PORT: [u16; 2] = [43000, 43001];
const SERVER_PORT: [u16; 2] = [44000, 44001];

#[ctor(unsafe)]
fn _log_init() {
  init();
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
  Client,
  Server,
}

impl Side {
  const fn peer(self) -> Self {
    match self {
      Self::Client => Self::Server,
      Self::Server => Self::Client,
    }
  }

  const fn idx(self) -> usize {
    match self {
      Self::Client => 0,
      Self::Server => 1,
    }
  }
}

/// One datagram traversing the simulated channel.
struct WireEvent {
  deliver_at: Instant,
  to: Side,
  path: usize,
  data: Vec<u8>,
}

/// Deterministic lossy, reordering in-memory channel driven by a virtual clock.
struct Channel {
  queue: VecDeque<WireEvent>,
  prng: u64,
  /// Impairments apply only after the handshake completed.
  active: bool,
  /// Client data datagrams handed to the wire.
  data_pkt: u64,
}

impl Channel {
  fn seeded() -> Self {
    Self {
      queue: VecDeque::new(),
      prng: 0x9e37_79b9_7f4a_7c15,
      active: false,
      data_pkt: 0,
    }
  }

  fn roll(&mut self) -> u32 {
    self.prng ^= self.prng << 13;
    self.prng ^= self.prng >> 7;
    self.prng ^= self.prng << 17;
    u32::try_from(self.prng % 1_000_000).unwrap_or(0)
  }

  /// Queues one datagram, dropping ~5% and delaying ~10% by 2-3 ticks.
  fn send(&mut self, now: Instant, from: Side, path: usize, data: &[u8]) {
    if from == Side::Client && data.get(1).copied() == Some(PKT_DATA) {
      self.data_pkt += 1;
    }
    let mut delay = PROP;
    if self.active {
      if self.roll() < DROP_PPM {
        return;
      }
      if self.roll() < REORDER_PPM {
        delay += Duration::from_millis(REORDER_TICK + u64::from(self.roll() % 2));
      }
    }
    self.queue.push_back(WireEvent {
      deliver_at: now + delay,
      to: from.peer(),
      path,
      data: data.to_vec(),
    });
  }

  /// Moves every due datagram into the destination inbox.
  fn pump(&mut self, now: Instant, inbox: &mut Inbox) {
    let mut keep = VecDeque::with_capacity(self.queue.len());
    while let Some(event) = self.queue.pop_front() {
      if event.deliver_at <= now {
        inbox[event.to.idx()].push((event.path, event.data));
      } else {
        keep.push_back(event);
      }
    }
    self.queue = keep;
  }
}

/// Delivered datagrams per endpoint: `(receiver path, wire bytes)`.
type Inbox = [Vec<(usize, Vec<u8>)>; 2];

fn fake_addr(port: u16) -> LinkAddr {
  let mut addr = LinkAddr::unspec(LinkKind::UdpV4);
  addr.ip[12..16].copy_from_slice(&[127, 0, 0, 1]);
  addr.port_hint = port;
  addr
}

/// One virtual round: deliver due datagrams, then poll both sessions.
fn exchange(
  cli: &mut MpSession,
  srv: &mut MpSession,
  chan: &mut Channel,
  inbox: &mut Inbox,
  now: Instant,
) {
  chan.pump(now, inbox);
  for (path, data) in mem::take(&mut inbox[1]) {
    let _ = srv.on_datagram(path, &data, now);
  }
  for (path, data) in mem::take(&mut inbox[0]) {
    let _ = cli.on_datagram(path, &data, now);
  }
  cli.poll_transmit(now, &mut |path, buf| {
    chan.send(now, Side::Client, path, buf);
    buf.len()
  });
  srv.poll_transmit(now, &mut |path, buf| {
    chan.send(now, Side::Server, path, buf);
    buf.len()
  });
}

/// Per-stream receive bookkeeping of the test.
#[derive(Default)]
struct Sink {
  data_of: HashMap<u32, Vec<u8>>,
  fin_of: HashMap<u32, bool>,
}

impl Sink {
  fn push(&mut self, chunk: Chunk) {
    self
      .data_of
      .entry(chunk.stream)
      .or_default()
      .extend_from_slice(&chunk.data);
    if chunk.fin {
      self.fin_of.insert(chunk.stream, true);
    }
  }

  fn byte(&self, id: u32) -> u64 {
    self.data_of.get(&id).map_or(0, Vec::len) as u64
  }

  fn fin(&self, id: u32) -> bool {
    self.fin_of.get(&id).copied().unwrap_or(false)
  }
}

/// Deterministic message body headed by its seed.
fn fill_msg(seed: u32, len: usize) -> Bytes {
  let mut buf = Vec::with_capacity(len);
  buf.extend_from_slice(&seed.to_le_bytes());
  let mut i = buf.len();
  while i < len {
    buf.push(
      (seed as u8)
        .wrapping_add(i as u8)
        .wrapping_mul(31)
        .wrapping_add(7),
    );
    i += 1;
  }
  Bytes::from(buf)
}

const fn msg_seed(stream_idx: u32, msg_idx: u32) -> u32 {
  stream_idx
    .wrapping_mul(MSG_PER_STREAM)
    .wrapping_add(msg_idx)
}

/// Expected ordered concatenation of one stream's messages.
fn expected_stream(stream_idx: u32) -> Vec<u8> {
  let mut out = Vec::with_capacity(MSG_BYTE * MSG_PER_STREAM as usize);
  for msg_idx in 0..MSG_PER_STREAM {
    out.extend_from_slice(&fill_msg(msg_seed(stream_idx, msg_idx), MSG_BYTE));
  }
  out
}

/// Long transfer over a lossy, reordering two-path channel must deliver every
/// byte and return the flight table, reinjection queue, window charge, send
/// queue, and reassembly blocks to zero.
#[test]
fn session_bounded_flight_and_clean_drain() -> Void {
  let t0 = Instant::now();
  let cfg = MpConfig::default();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), CLIENT_PORT.to_vec(), t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, SERVER_PORT.to_vec(), t0)?;
  for (idx, port) in SERVER_PORT.iter().enumerate() {
    cli.add_path(u16::try_from(idx)?, fake_addr(*port), t0)?;
  }
  for (idx, port) in CLIENT_PORT.iter().enumerate() {
    srv.add_path(u16::try_from(idx)?, fake_addr(*port), t0)?;
  }

  let mut chan = Channel::seeded();
  let mut inbox: Inbox = [Vec::new(), Vec::new()];
  let mut now = t0;

  // Complete the handshake cleanly, then enable loss and reordering.
  for _ in 0..256 {
    now += STEP;
    exchange(&mut cli, &mut srv, &mut chan, &mut inbox, now);
    if cli.is_active() && srv.is_active() {
      break;
    }
  }
  assert!(
    cli.is_active() && srv.is_active(),
    "handshake did not complete"
  );
  assert_eq!(cli.path_li_len(), 2);
  chan.active = true;

  // Multiple ordered streams, each fragmented into many near-MTU chunks.
  let mut stream_li = Vec::with_capacity(STREAM_TOTAL as usize);
  for stream_idx in 0..STREAM_TOTAL {
    let id = cli.open_stream(StreamClass::Highspeed, true);
    for msg_idx in 0..MSG_PER_STREAM {
      cli.queue_send(id, fill_msg(msg_seed(stream_idx, msg_idx), MSG_BYTE))?;
    }
    cli.finish_stream(id)?;
    stream_li.push(id);
  }

  let mut sink = Sink::default();
  let mut round: u32 = 0;
  loop {
    round += 1;
    assert!(
      round <= ROUND_MAX,
      "simulation did not drain within {ROUND_MAX} rounds"
    );
    now += STEP;
    exchange(&mut cli, &mut srv, &mut chan, &mut inbox, now);
    while let Some(chunk) = srv.poll_chunk() {
      sink.push(chunk);
    }

    let st = cli.stats();
    let (flight_cnt, flight_byte, rtx_len, wnd_used, ..) = cli.debug_flight(now);
    let drained = stream_li.iter().all(|id| sink.fin(*id))
      && st.inflight == 0
      && st.send_queue == 0
      && st.buffered == 0
      && flight_cnt == 0
      && flight_byte == 0
      && rtx_len == 0
      && wnd_used == 0
      && chan.queue.is_empty()
      && srv.debug_block_cnt() == 0;
    if drained && round >= ROUND_MIN && chan.data_pkt >= DATA_PKT_MIN {
      break;
    }
  }

  // Byte-exact delivery of every ordered stream.
  for (stream_idx, &id) in stream_li.iter().enumerate() {
    let want = expected_stream(u32::try_from(stream_idx)?);
    assert!(sink.fin(id), "stream {id} never delivered FIN");
    assert_eq!(
      sink.data_of.get(&id).map(Vec::as_slice),
      Some(want.as_slice()),
      "stream {id} payload mismatch"
    );
    assert_eq!(sink.byte(id), want.len() as u64);
  }
  let data_pkt = chan.data_pkt;
  assert!(
    data_pkt >= DATA_PKT_MIN,
    "too few full data datagrams: {data_pkt}"
  );

  // Bounded-memory release invariants.
  let st = cli.stats();
  assert_eq!(st.inflight, 0);
  assert_eq!(st.send_queue, 0);
  assert_eq!(st.buffered, 0);
  let (flight_cnt, flight_byte, rtx_len, wnd_used, ..) = cli.debug_flight(now);
  assert_eq!(flight_cnt, 0);
  assert_eq!(flight_byte, 0);
  assert_eq!(rtx_len, 0);
  assert_eq!(wnd_used, 0);
  assert_eq!(srv.debug_block_cnt(), 0);
  assert_eq!(cli.path_li_len(), 2);
  OK
}

/// Delivers every due datagram and asserts both endpoints decode it cleanly.
fn deliver_ok(
  cli: &mut MpSession,
  srv: &mut MpSession,
  chan: &mut Channel,
  inbox: &mut Inbox,
  now: Instant,
) {
  chan.pump(now, inbox);
  for (path, data) in mem::take(&mut inbox[1]) {
    let res = srv.on_datagram(path, &data, now);
    assert!(
      res.is_ok(),
      "server rejected datagram on path {path}: {res:?}"
    );
  }
  for (path, data) in mem::take(&mut inbox[0]) {
    let res = cli.on_datagram(path, &data, now);
    assert!(
      res.is_ok(),
      "client rejected datagram on path {path}: {res:?}"
    );
  }
}

/// A full-MTU data packet racing a due piggybacked ACK must either carry the
/// whole ACK or none of it: a truncated trailing ACK corrupts the datagram.
#[test]
fn reliable_path_full_mtu_with_piggybacked_ack_never_corrupts() -> Void {
  let t0 = Instant::now();
  // A small advertised window keeps the transfer spread across rounds, so
  // full-MTU outbound data is repeatedly available while an ACK is due.
  let cfg = MpConfig {
    recv_wnd_max: PEER_WND_BYTE,
    init_wnd: PEER_WND_BYTE,
    ..Default::default()
  };
  let mut cli = MpSession::new(Role::Client, cfg.clone(), CLIENT_PORT.to_vec(), t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, SERVER_PORT.to_vec(), t0)?;
  cli.add_path_with_caps(0, fake_addr(SERVER_PORT[0]), LinkCaps::RELIABLE_STREAM, t0)?;
  srv.add_path_with_caps(0, fake_addr(CLIENT_PORT[0]), LinkCaps::RELIABLE_STREAM, t0)?;

  let mut chan = Channel::seeded();
  let mut inbox: Inbox = [Vec::new(), Vec::new()];
  let mut now = t0;

  // Complete the handshake cleanly.
  for _ in 0..256 {
    now += STEP;
    deliver_ok(&mut cli, &mut srv, &mut chan, &mut inbox, now);
    cli.poll_transmit(now, &mut |path, buf| {
      chan.send(now, Side::Client, path, buf);
      buf.len()
    });
    srv.poll_transmit(now, &mut |path, buf| {
      chan.send(now, Side::Server, path, buf);
      buf.len()
    });
    if cli.is_active() && srv.is_active() {
      break;
    }
  }
  assert!(
    cli.is_active() && srv.is_active(),
    "handshake did not complete"
  );

  // 64 messages of 4 KiB each: every message still emits multiple full-MTU
  // data packets while fitting inside the 16 KiB ordered receive window.
  const RELIABLE_MSG_BYTE: usize = 4 * 1024;
  const RELIABLE_MSG_CNT: u32 = 64;
  let cli_stream = cli.open_stream(StreamClass::Highspeed, true);
  let mut want = Vec::with_capacity(RELIABLE_MSG_BYTE * RELIABLE_MSG_CNT as usize);
  for msg_idx in 0..RELIABLE_MSG_CNT {
    let msg = fill_msg(msg_idx, RELIABLE_MSG_BYTE);
    want.extend_from_slice(&msg);
    cli.queue_send(cli_stream, msg)?;
  }
  cli.finish_stream(cli_stream)?;

  // Server-side replies drive `ack_due` on the client every round.
  let srv_stream = srv.open_stream(StreamClass::Smooth, true);
  let mut reply_want = Vec::new();
  let mut srv_fin = false;
  let mut cli_sink = Sink::default();
  let mut srv_sink = Sink::default();
  let mut round: u32 = 0;
  loop {
    round += 1;
    assert!(
      round <= ROUND_MAX,
      "simulation did not drain within {ROUND_MAX} rounds"
    );
    now += STEP;
    deliver_ok(&mut cli, &mut srv, &mut chan, &mut inbox, now);

    let mut srv_got = false;
    while let Some(chunk) = srv.poll_chunk() {
      srv_sink.push(chunk);
      srv_got = true;
    }
    if srv_got && !srv_fin {
      let reply = fill_msg(round, REPLY_BYTE);
      reply_want.extend_from_slice(&reply);
      srv.queue_send(srv_stream, reply)?;
    }
    if srv_sink.fin(cli_stream) && !srv_fin {
      srv.finish_stream(srv_stream)?;
      srv_fin = true;
    }
    while let Some(chunk) = cli.poll_chunk() {
      cli_sink.push(chunk);
    }

    cli.poll_transmit(now, &mut |path, buf| {
      chan.send(now, Side::Client, path, buf);
      buf.len()
    });
    srv.poll_transmit(now, &mut |path, buf| {
      chan.send(now, Side::Server, path, buf);
      buf.len()
    });

    let st_cli = cli.stats();
    let st_srv = srv.stats();
    let (cli_flight, _, cli_rtx, ..) = cli.debug_flight(now);
    let (srv_flight, _, srv_rtx, ..) = srv.debug_flight(now);
    let drained = srv_sink.fin(cli_stream)
      && cli_sink.fin(srv_stream)
      && st_cli.inflight == 0
      && st_srv.inflight == 0
      && cli_flight == 0
      && srv_flight == 0
      && cli_rtx == 0
      && srv_rtx == 0
      && st_cli.send_queue == 0
      && st_srv.send_queue == 0
      && chan.queue.is_empty();
    if drained {
      break;
    }
  }

  // Byte-exact delivery of both ordered streams.
  assert!(
    srv_sink.fin(cli_stream),
    "client stream never delivered FIN"
  );
  assert!(
    cli_sink.fin(srv_stream),
    "server stream never delivered FIN"
  );
  assert_eq!(
    srv_sink.data_of.get(&cli_stream).map(Vec::as_slice),
    Some(want.as_slice()),
    "client stream payload mismatch"
  );
  assert_eq!(
    cli_sink.data_of.get(&srv_stream).map(Vec::as_slice),
    Some(reply_want.as_slice()),
    "server reply payload mismatch"
  );
  assert_eq!(srv_sink.byte(cli_stream), want.len() as u64);
  assert_eq!(cli_sink.byte(srv_stream), reply_want.len() as u64);

  // Both endpoints must release every flight, reinjection, and window resource.
  let st_cli = cli.stats();
  let st_srv = srv.stats();
  assert_eq!(st_cli.inflight, 0);
  assert_eq!(st_srv.inflight, 0);
  let (cli_flight, _, cli_rtx, ..) = cli.debug_flight(now);
  let (srv_flight, _, srv_rtx, ..) = srv.debug_flight(now);
  assert_eq!(cli_flight, 0);
  assert_eq!(srv_flight, 0);
  assert_eq!(cli_rtx, 0);
  assert_eq!(srv_rtx, 0);
  OK
}
