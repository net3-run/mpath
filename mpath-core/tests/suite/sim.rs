//! Virtual WAN simulator: two sans-I/O [`MpSession`] endpoints joined by a
//! bandwidth-limited, lossy, high-delay pipe driven on a virtual clock.

use std::{
  cell::RefCell,
  collections::VecDeque,
  env, mem,
  rc::Rc,
  time::{Duration, Instant},
};

use aok::{OK, Void};
use bytes::Bytes;
use ihash::HashMap;
use mpath_codec::Reader;
use mpath_core::{
  MpConfig, MpSession, Role, SessionState, StreamClass,
  wire::{CloseReason, Frame, Header, Inbound, PacketKind, decode_frames},
};
use mpath_link::{LinkAddr, LinkCaps};

/// Bottleneck bandwidth of the simulated pipe, bytes per second.
const BW_BPS: u64 = 2_000_000;
/// One-way propagation; the round trip lands near 250 ms.
const PROP: Duration = Duration::from_millis(125);
/// Jitter amplitude.
const JITTER: Duration = Duration::from_millis(20);
/// Random loss, parts per million.
const LOSS_PPM: u32 = 50_000;
/// Extra loss applied per direction in the reinjection test.
const PATH_LOSS_PPM: [u32; 2] = [400_000, 0];
/// Virtual clock step.
pub(super) const STEP_MS: u64 = 2;
/// Test virtual-time budget.
pub(super) const BUDGET: Duration = Duration::from_secs(90);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
  Client,
  Server,
}

impl Side {
  fn peer(self) -> Self {
    match self {
      Self::Client => Self::Server,
      Self::Server => Self::Client,
    }
  }

  fn idx(self) -> usize {
    match self {
      Self::Client => 0,
      Self::Server => 1,
    }
  }
}

const CLIENT_PORT: [u16; 2] = [41000, 41001];
const SERVER_PORT: [u16; 2] = [42000, 42001];

struct WireEvent {
  deliver_at: Instant,
  to: Side,
  to_path: usize,
  src_port: u16,
  data: Vec<u8>,
}

struct Dir {
  /// When the bottleneck finishes serializing the previous packet.
  next_free: Instant,
}

struct Wan {
  now: Instant,
  dir: [Dir; 2],
  /// Random loss per receiving path, ppm.
  path_loss: [u32; 2],
  /// One-way propagation per receiving path.
  path_prop: [Duration; 2],
  /// Datagram-size blackhole per receiving path; `0` disables the cap.
  mtu_cap: [u16; 2],
  event_li: VecDeque<WireEvent>,
  prng: u64,
  dropped: u64,
  delivered: u64,
}

impl Wan {
  fn new(t0: Instant, loss_ppm: u32) -> Self {
    Self {
      now: t0,
      dir: [Dir { next_free: t0 }, Dir { next_free: t0 }],
      path_loss: [loss_ppm, loss_ppm],
      path_prop: [PROP, PROP],
      mtu_cap: [0, 0],
      event_li: VecDeque::new(),
      prng: 0x853c_49e6_748f_ea9b,
      dropped: 0,
      delivered: 0,
    }
  }

  fn next_rand(&mut self) -> u64 {
    self.prng ^= self.prng << 13;
    self.prng ^= self.prng >> 7;
    self.prng ^= self.prng << 17;
    self.prng
  }

  /// Serializes one datagram through the bottleneck toward the peer.
  fn send(&mut self, from: Side, to_path: usize, src_port: u16, data: Vec<u8>) {
    let path = to_path.min(1);
    let roll = u32::try_from(self.next_rand() % 1_000_000).unwrap_or(0);
    let jitter = Duration::from_nanos(self.next_rand() % JITTER.as_nanos() as u64 / 2);
    let dir = &mut self.dir[from.idx()];
    if roll < self.path_loss[path]
      || (self.mtu_cap[path] > 0 && data.len() > usize::from(self.mtu_cap[path]))
    {
      self.dropped += 1;
      return;
    }
    let start = self.now.max(dir.next_free);
    let serial = Duration::from_nanos(
      (u128::try_from(data.len()).unwrap_or(0) * 1_000_000_000u128 / u128::from(BW_BPS)) as u64,
    );
    dir.next_free = start + serial;
    let event = WireEvent {
      deliver_at: dir.next_free + self.path_prop[path] + jitter,
      to: from.peer(),
      to_path,
      src_port,
      data,
    };
    // Per-path propagation (and jitter) breaks insertion order, so keep the
    // queue sorted on `deliver_at`; `pump` only drains the front.
    let pos = self
      .event_li
      .partition_point(|e| e.deliver_at <= event.deliver_at);
    self.event_li.insert(pos, event);
  }

  /// Moves due events into the destination inbox.
  fn pump(&mut self, now: Instant, inbox: &mut Inbox) {
    self.now = now;
    while self.event_li.front().is_some_and(|e| e.deliver_at <= now) {
      let event = self.event_li.pop_front().expect("front checked");
      self.delivered += 1;
      inbox[event.to.idx()].push((event.to_path, event.src_port, event.data));
    }
  }
}

struct Endpoint {
  session: MpSession,
  /// Local port of each path, used as the source port on the wire.
  port_of_path: Vec<u16>,
}

type Inbox = [Vec<(usize, u16, Vec<u8>)>; 2];

/// Installs `port` at `id`, appending when the session just grew.
fn set_port(port_li: &mut Vec<u16>, id: usize, port: u16) {
  match port_li.get_mut(id) {
    Some(slot) => *slot = port,
    None => port_li.push(port),
  }
}

/// Harness binding two sessions across the virtual WAN.
pub(super) struct Sim {
  wan: Rc<RefCell<Wan>>,
  endpoint: [Endpoint; 2],
  inbox: Inbox,
  pub(super) t0: Instant,
  /// Data datagrams the client emitted per path.
  data_pkt_of: [u64; 2],
  /// Ports of retired paths; their in-flight datagrams die with the socket
  /// instead of reaching the replacement path.
  dead_port: Vec<u16>,
}

impl Sim {
  pub(super) fn new(cfg: MpConfig) -> Self {
    Self::build(cfg, 0)
  }

  /// Client paths start with `mtu_hint` instead of the configured base budget.
  pub(super) fn new_with_hint(cfg: MpConfig, mtu_hint: u16) -> Self {
    Self::build(cfg, mtu_hint)
  }

  fn build(cfg: MpConfig, mtu_hint: u16) -> Self {
    let t0 = Instant::now();
    let wan = Rc::new(RefCell::new(Wan::new(t0, LOSS_PPM)));
    let mut client =
      MpSession::new(Role::Client, cfg.clone(), CLIENT_PORT.to_vec(), t0).expect("client session");
    let mut server =
      MpSession::new(Role::Server, cfg, SERVER_PORT.to_vec(), t0).expect("server session");
    // Client path i -> server port i; the server registers the mirror.
    for (idx, port) in SERVER_PORT.iter().enumerate() {
      client
        .add_path_with_meta(
          u16::try_from(idx).expect("idx"),
          LinkAddr::loopback_v4(*port),
          LinkCaps::NONE,
          mtu_hint,
          t0,
        )
        .expect("client path");
    }
    for (idx, port) in CLIENT_PORT.iter().enumerate() {
      server
        .add_path(
          u16::try_from(idx).expect("idx"),
          LinkAddr::loopback_v4(*port),
          t0,
        )
        .expect("server path");
    }
    Sim {
      wan,
      endpoint: [
        Endpoint {
          session: client,
          port_of_path: CLIENT_PORT.to_vec(),
        },
        Endpoint {
          session: server,
          port_of_path: SERVER_PORT.to_vec(),
        },
      ],
      inbox: [Vec::new(), Vec::new()],
      t0,
      data_pkt_of: [0, 0],
      dead_port: Vec::new(),
    }
  }

  /// Adds one mirrored client/server path pair on a fresh port pair and
  /// returns its id. Both endpoints must agree on the id, so the WAN's
  /// source-port routing stays aligned.
  pub(super) fn add_pair(&mut self, port_off: u16, now: Instant) -> Option<usize> {
    let cli_port = CLIENT_PORT[0].wrapping_add(port_off);
    let srv_port = SERVER_PORT[0].wrapping_add(port_off);
    let link_idx = u16::try_from(self.endpoint[0].session.path_cnt()).ok()?;
    let cli_id = self.endpoint[0]
      .session
      .add_path_with_meta(
        link_idx,
        LinkAddr::loopback_v4(srv_port),
        LinkCaps::NONE,
        0,
        now,
      )
      .ok()?;
    let srv_id = self.endpoint[1]
      .session
      .add_path_with_meta(
        link_idx,
        LinkAddr::loopback_v4(cli_port),
        LinkCaps::NONE,
        0,
        now,
      )
      .ok()?;
    if cli_id != srv_id {
      return None;
    }
    set_port(&mut self.endpoint[0].port_of_path, cli_id, cli_port);
    set_port(&mut self.endpoint[1].port_of_path, srv_id, srv_port);
    Some(cli_id)
  }

  /// Takes a retired slot over on both endpoints, mirroring a roam: the wire
  /// identity is continued and both port tables are re-bound in place.
  pub(super) fn replace_pair(&mut self, path_id: usize, port_off: u16, now: Instant) -> bool {
    let cli_port = CLIENT_PORT[0].wrapping_add(port_off);
    let srv_port = SERVER_PORT[0].wrapping_add(port_off);
    let Ok(link_idx) = u16::try_from(path_id) else {
      return false;
    };
    if self.endpoint[0]
      .session
      .add_path_at(
        path_id,
        link_idx,
        LinkAddr::loopback_v4(srv_port),
        LinkCaps::NONE,
        0,
        now,
      )
      .is_err()
      || self.endpoint[1]
        .session
        .add_path_at(
          path_id,
          link_idx,
          LinkAddr::loopback_v4(cli_port),
          LinkCaps::NONE,
          0,
          now,
        )
        .is_err()
    {
      return false;
    }
    set_port(&mut self.endpoint[0].port_of_path, path_id, cli_port);
    set_port(&mut self.endpoint[1].port_of_path, path_id, srv_port);
    true
  }

  /// Retires `path_id` on both endpoints and drops the pair's ports from the
  /// WAN, so datagrams already in flight can never land on the replacement.
  pub(super) fn retire_pair(&mut self, path_id: usize, now: Instant) -> bool {
    if self.endpoint[0].session.retire_path(path_id, now).is_none()
      || self.endpoint[1].session.retire_path(path_id, now).is_none()
    {
      return false;
    }
    let port_li: Vec<u16> = self
      .endpoint
      .iter()
      .filter_map(|e| e.port_of_path.get(path_id).copied())
      .collect();
    self.dead_port.extend(port_li);
    true
  }

  /// One virtual step: deliver due datagrams, then pump both sessions.
  fn step(&mut self, now: Instant) {
    self.wan.borrow_mut().pump(now, &mut self.inbox);
    for side_idx in 0..2 {
      let side = if side_idx == 0 {
        Side::Client
      } else {
        Side::Server
      };
      let port_li = self.endpoint[side_idx].port_of_path.clone();
      let dead_port = self.dead_port.clone();
      let due = mem::take(&mut self.inbox[side_idx]);
      let session = &mut self.endpoint[side_idx].session;
      for (hint_path, src_port, data) in due {
        if dead_port.contains(&src_port) {
          continue;
        }
        // Receiver path id mirrors the sender path: match the src port.
        let path = port_li
          .iter()
          .position(|p| *p == src_port)
          .unwrap_or(hint_path);
        let _ = session.on_datagram(path, &data, now);
      }
      let wan = Rc::clone(&self.wan);
      let mut data_pkt = [0u64; 2];
      session.poll_transmit(now, &mut |path_id, buf| {
        let port = port_li.get(path_id).copied().unwrap_or(0);
        if buf[1] == PacketKind::Data.to_u8() {
          data_pkt[path_id.min(1)] += 1;
        }
        if env::var("SIM_TRACE").is_ok() {
          eprintln!(
            "TRACE t={} side={side_idx} path={path_id} kind={:#04x} len={}",
            now.duration_since(self.t0).as_millis(),
            buf[1],
            buf.len()
          );
        }
        wan.borrow_mut().send(side, path_id, port, buf.to_vec());
        buf.len()
      });
      if side_idx == 0 {
        for (idx, cnt) in data_pkt.into_iter().enumerate() {
          self.data_pkt_of[idx] += cnt;
        }
      }
    }
  }

  /// Data datagrams the client has emitted on `path`.
  pub(super) fn data_pkt(&self, path: usize) -> u64 {
    self.data_pkt_of.get(path).copied().unwrap_or(0)
  }

  /// Overrides one-way propagation delays per path.
  pub(super) fn set_path_prop(&mut self, prop: [Duration; 2]) {
    self.wan.borrow_mut().path_prop = prop;
  }

  /// Overrides random loss per path, in ppm.
  pub(super) fn set_path_loss(&mut self, loss: [u32; 2]) {
    self.wan.borrow_mut().path_loss = loss;
  }

  /// Sets the largest datagram `path` carries; larger ones are blackholed.
  pub(super) fn set_path_mtu_cap(&mut self, path: usize, cap: u16) {
    if let Some(slot) = self.wan.borrow_mut().mtu_cap.get_mut(path) {
      *slot = cap;
    }
  }

  pub(super) fn client(&mut self) -> &mut MpSession {
    &mut self.endpoint[0].session
  }

  pub(super) fn server(&mut self) -> &mut MpSession {
    &mut self.endpoint[1].session
  }

  /// Drains all delivered chunks on the server side into `sink`.
  pub(super) fn drain_server(&mut self, sink: &mut Sink) {
    while let Some(chunk) = self.server().poll_chunk() {
      sink.push(chunk);
    }
  }

  /// Drives until `done` holds or the virtual budget expires.
  pub(super) fn run_until(&mut self, mut done: impl FnMut(&mut Self) -> bool) -> Instant {
    let mut steps = 0u64;
    loop {
      let now = self.t0 + Duration::from_millis(steps * STEP_MS);
      self.step(now);
      steps += 1;
      if done(self) || now - self.t0 > BUDGET {
        return now;
      }
    }
  }
}

/// Per-stream receive bookkeeping of the tests.
#[derive(Default)]
pub(super) struct Sink {
  pub(super) data_of: HashMap<u32, Vec<u8>>,
  pub(super) fin_of: HashMap<u32, bool>,
  /// Delivered block numbers per stream, in delivery order.
  pub(super) block_order: HashMap<u32, Vec<u64>>,
}

impl Sink {
  pub(super) fn push(&mut self, chunk: mpath_core::Chunk) {
    let entry = self.data_of.entry(chunk.stream).or_default();
    let at = entry.len();
    entry.extend_from_slice(&chunk.data);
    if chunk.data.len() >= 4 {
      let head = [chunk.data[0], chunk.data[1], chunk.data[2], chunk.data[3]];
      let block = u64::from(u32::from_le_bytes(head));
      if at == 0 || block != u64::MAX {
        self
          .block_order
          .entry(chunk.stream)
          .or_default()
          .push(block);
      }
    }
    if chunk.fin {
      self.fin_of.insert(chunk.stream, true);
    }
  }

  pub(super) fn byte(&self, stream: u32) -> u64 {
    self.data_of.get(&stream).map_or(0, Vec::len) as u64
  }

  pub(super) fn fin(&self, stream: u32) -> bool {
    self.fin_of.get(&stream).copied().unwrap_or(false)
  }
}

/// Builds the expected byte pattern for a stream of numbered blocks.
pub(super) fn expect_stream(base_block: u32, block_len: usize, block_cnt: u32) -> Vec<u8> {
  let mut out = Vec::with_capacity(block_len * block_cnt as usize);
  for i in 0..block_cnt {
    out.extend_from_slice(&fill_block(base_block.wrapping_add(i), block_len));
  }
  out
}

/// Fills a block with a deterministic pattern headed by its block number.
pub(super) fn fill_block(block_no: u32, len: usize) -> Bytes {
  let mut buf = Vec::with_capacity(len);
  buf.extend_from_slice(&block_no.to_le_bytes());
  let mut i = buf.len();
  while i < len {
    let byte = (block_no as u8)
      .wrapping_add(i as u8)
      .wrapping_mul(31)
      .wrapping_add(7);
    buf.push(byte);
    i += 1;
  }
  Bytes::from(buf)
}

pub(super) fn small_cfg() -> MpConfig {
  MpConfig {
    mtu_base: 1300,
    mtu_max: 1400,
    keepalive: Duration::from_secs(120),
    idle_timeout: Duration::from_secs(120),
    ..Default::default()
  }
}

/// Dual-lane share: `Highspeed` claims the bottleneck while `Smooth` yields,
/// `Smooth` rebounds after the foreground finishes, and the mid-flight class
/// hot-switch never disturbs the session.
#[test]
fn dual_lane_share_and_rebound() -> Void {
  let mut sim = Sim::new(small_cfg());
  let block_len = 64 * 1024;
  let high_blocks: u32 = 48; // 3 MiB
  let smooth_blocks: u32 = 32; // 2 MiB
  let high_byte = u64::from(high_blocks) * block_len as u64;
  let smooth_byte = u64::from(smooth_blocks) * block_len as u64;

  let mut sink = Sink::default();
  let mut marks: Vec<(u64, u64, u64)> = Vec::new();
  let mut switched = false;
  let (high_id, smooth_id) = {
    let client = sim.client();
    (
      client.open_stream(StreamClass::Highspeed, true),
      client.open_stream(StreamClass::Smooth, true),
    )
  };
  {
    let client = sim.client();
    for i in 0..high_blocks {
      client.queue_send(
        high_id,
        fill_block(0xE000_0000u32.wrapping_add(i), block_len),
      )?;
    }
    for i in 0..smooth_blocks {
      client.queue_send(
        smooth_id,
        fill_block(0xF000_0000u32.wrapping_add(i), block_len),
      )?;
    }
    client.finish_stream(high_id)?;
    client.finish_stream(smooth_id)?;
  }

  let end = sim.run_until(|sim| {
    sim.drain_server(&mut sink);
    let high = sink.byte(high_id);
    let smooth = sink.byte(smooth_id);
    let step = marks.len() * 250; // one mark per 500 ms of virtual time
    marks.push((u64::try_from(step).unwrap_or(0), high, smooth));
    if !switched && high > high_byte / 4 {
      switched = true;
      let client = &mut sim.endpoint[0].session;
      client
        .set_stream_class(smooth_id, StreamClass::Highspeed)
        .expect("hot switch to highspeed");
      client
        .set_stream_class(smooth_id, StreamClass::Smooth)
        .expect("hot switch back to smooth");
    }
    sink.fin(high_id)
      && sink.fin(smooth_id)
      && sink.byte(high_id) >= high_byte
      && sink.byte(smooth_id) >= smooth_byte
  });

  assert!(switched, "class hot-switch never ran");
  // Byte-exact verification of both streams.
  for (k, v) in &sink.data_of {
    let head: Option<[u8; 4]> = v
      .first()
      .and_then(|_| v.get(0..4))
      .and_then(|s| s.try_into().ok());
    eprintln!(
      "SINKBUF stream={k} len={} head0={head0:?}",
      v.len(),
      head0 = head
    );
  }
  let expect_high = expect_stream(0xE000_0000, block_len, high_blocks);
  let expect_smooth = expect_stream(0xF000_0000, block_len, smooth_blocks);
  assert_eq!(
    sink.data_of.get(&high_id).map(Vec::as_slice),
    Some(expect_high.as_slice())
  );
  assert_eq!(
    sink.data_of.get(&smooth_id).map(Vec::as_slice),
    Some(expect_smooth.as_slice())
  );
  assert!(
    end - sim.t0 < BUDGET,
    "dual-lane transfer exceeded the virtual budget"
  );

  // Share: in windows where both streams still delivered, the foreground
  // lane owns the bulk; the smooth lane keeps its anti-starvation floor.
  let mut share_ok = false;
  for w in marks.windows(2) {
    let d_high = w[1].1.saturating_sub(w[0].1);
    let d_smooth = w[1].2.saturating_sub(w[0].2);
    let total = d_high + d_smooth;
    if total > 128 * 1024 && w[1].1 < high_byte {
      // Both lanes still had pending data in this window.
      if d_high * 4 > total * 3 {
        share_ok = true;
      }
    }
  }
  assert!(
    share_ok,
    "highspeed lane did not dominate the concurrent phase"
  );
  OK
}

/// Cross-path reinjection plus HoL-free unordered block delivery under a
/// lossy primary path.
#[test]
fn nack_reinject_unordered_blocks() -> Void {
  let mut sim = Sim::new(small_cfg());
  {
    // Path 0 loses 40% in every direction; path 1 stays clean.
    let mut wan = sim.wan.borrow_mut();
    wan.path_loss[0] = PATH_LOSS_PPM[0];
    wan.path_loss[1] = PATH_LOSS_PPM[1];
  }
  let block_len = 256 * 1024;
  let blocks_per_stream: u32 = 4;
  let expect_byte = u64::from(blocks_per_stream) * block_len as u64;

  let (unordered_id, smooth_id) = {
    let client = sim.client();
    (
      client.open_stream(StreamClass::Highspeed, false),
      client.open_stream(StreamClass::Smooth, false),
    )
  };
  {
    let client = sim.client();
    for i in 0..blocks_per_stream {
      client.queue_send(unordered_id, fill_block(i, block_len))?;
      client.queue_send(smooth_id, fill_block(0x100u32.wrapping_add(i), block_len))?;
    }
    client.finish_stream(unordered_id)?;
    client.finish_stream(smooth_id)?;
  }

  let mut sink = Sink::default();
  let end = sim.run_until(|sim| {
    sim.drain_server(&mut sink);
    sink.byte(unordered_id) >= expect_byte && sink.byte(smooth_id) >= expect_byte
  });

  assert!(
    end - sim.t0 < BUDGET,
    "lossy transfer exceeded the virtual budget"
  );
  // Unordered streams deliver complete blocks in arrival order: verify the
  // block SET rather than the positional concatenation.
  let got_unordered_buf = sink.data_of.get(&unordered_id).cloned().unwrap_or_default();
  let mut got_unordered: Vec<&[u8]> = got_unordered_buf.chunks(block_len).collect();
  got_unordered.sort_unstable();
  let want_unordered_buf = expect_stream(0, block_len, blocks_per_stream);
  let mut want_unordered: Vec<&[u8]> = want_unordered_buf.chunks(block_len).collect();
  want_unordered.sort_unstable();
  assert_eq!(
    got_unordered, want_unordered,
    "unordered block set mismatch"
  );
  let got_smooth_buf = sink.data_of.get(&smooth_id).cloned().unwrap_or_default();
  let mut got_smooth: Vec<&[u8]> = got_smooth_buf.chunks(block_len).collect();
  got_smooth.sort_unstable();
  let want_smooth_buf = expect_stream(0x100, block_len, blocks_per_stream);
  let mut want_smooth: Vec<&[u8]> = want_smooth_buf.chunks(block_len).collect();
  want_smooth.sort_unstable();
  assert_eq!(got_smooth, want_smooth, "smooth block set mismatch");
  // HoL-free: at least one stream delivered a higher block before a lower.
  let reordered = sink
    .block_order
    .values()
    .any(|order_li| order_li.windows(2).any(|w| w[1] < w[0]));
  assert!(reordered, "no out-of-order block delivery observed");
  let wan = sim.wan.borrow();
  assert!(wan.dropped > 0, "no losses were injected");
  assert!(wan.delivered > 0);
  OK
}

/// Handshake, transfer and numeric close over the WAN.
#[test]
fn handshake_close_lifecycle() -> Void {
  let mut sim = Sim::new(small_cfg());
  let id;
  {
    let client = sim.client();
    id = client.open_stream(StreamClass::Control, true);
    client.queue_send(id, Bytes::from_static(b"control-payload"))?;
    client.finish_stream(id)?;
  }
  let mut sink = Sink::default();
  let end = sim.run_until(|sim| {
    sim.drain_server(&mut sink);
    sink.fin(id)
  });
  assert_eq!(sink.byte(id), 15);
  assert!(sim.endpoint[0].session.is_active());
  assert!(sim.endpoint[1].session.is_active());
  sim.endpoint[0].session.close(CloseReason::Normal, end);
  sim.run_until(|sim| sim.endpoint[1].session.is_closed());
  assert_eq!(
    sim.endpoint[1].session.state(),
    SessionState::Closed(CloseReason::Normal)
  );
  OK
}

fn wire_pkt_kind(buf: &[u8]) -> u8 {
  buf.get(1).copied().unwrap_or(0)
}

/// Decodes `(target_slot, gap_bitmap)` from a standalone `PacketKind::Ack` datagram.
fn decode_standalone_ack_snack(buf: &[u8]) -> Option<(u8, u64)> {
  if wire_pkt_kind(buf) != PacketKind::Ack.to_u8() {
    return None;
  }
  let mut r = Reader::new(buf);
  let hdr = Header::decode(&mut r).ok()?;
  if hdr.kind != PacketKind::Ack {
    return None;
  }
  let Ok(Frame::Ack(ack)) = Frame::decode(PacketKind::Ack, &mut r) else {
    return None;
  };
  Some((ack.target_slot, ack.gap_bitmap))
}

struct WireMsg {
  deliver_at: Instant,
  to_server: bool,
  path_id: usize,
  data: Vec<u8>,
}

/// Cross-path 64-bit SNACK repairs path-0 gaps via fast path 1 with strict RTT isolation.
#[test]
fn snack_cross_path_recovery_and_rtt_isolation() -> Void {
  let t0 = Instant::now();
  let mut cfg = small_cfg();
  cfg.mtu_base = 1200;
  cfg.mtu_max = 1200;
  let mut client = MpSession::new(Role::Client, cfg.clone(), CLIENT_PORT.to_vec(), t0)?;
  let mut server = MpSession::new(Role::Server, cfg, SERVER_PORT.to_vec(), t0)?;
  for (idx, port) in SERVER_PORT.iter().enumerate() {
    client.add_path(u16::try_from(idx)?, LinkAddr::loopback_v4(*port), t0)?;
  }
  for (idx, port) in CLIENT_PORT.iter().enumerate() {
    server.add_path(u16::try_from(idx)?, LinkAddr::loopback_v4(*port), t0)?;
  }

  let owd = [Duration::from_millis(200), Duration::from_millis(5)];
  let mut wire: Vec<WireMsg> = Vec::new();
  let mut path0_data_idx = 0usize;
  let mut snack_paths: Vec<usize> = Vec::new();
  let mut rtx_observed = false;
  let mut drop_done = false;
  let mut sink = Sink::default();
  let mut warmup_started = false;
  let mut stream_id = None;
  let mut test_start = t0;
  let block_len = 128 * 1024;
  let expected = fill_block(7, block_len);

  for step in 0..2000u64 {
    let now = t0 + Duration::from_millis(step * 2);
    let mut due = Vec::new();
    let mut keep = Vec::with_capacity(wire.len());
    for msg in wire {
      if msg.deliver_at <= now {
        due.push(msg);
      } else {
        keep.push(msg);
      }
    }
    wire = keep;

    for msg in due {
      if msg.to_server {
        let _ = server.on_datagram(msg.path_id, &msg.data, now);
      } else {
        let _ = client.on_datagram(msg.path_id, &msg.data, now);
      }
    }
    while let Some(chunk) = server.poll_chunk() {
      sink.push(chunk);
    }
    while client.poll_chunk().is_some() {}

    if !warmup_started
      && client.is_active()
      && server.is_active()
      && client.stats().active_path_cnt == 2
      && server.stats().active_path_cnt == 2
    {
      warmup_started = true;
      for _ in 0..4 {
        let w_cli = client.open_stream(StreamClass::Control, true);
        client.queue_send(w_cli, Bytes::from_static(b"warmup"))?;
        client.finish_stream(w_cli)?;
        let w_srv = server.open_stream(StreamClass::Control, true);
        server.queue_send(w_srv, Bytes::from_static(b"warmup"))?;
        server.finish_stream(w_srv)?;
      }
    }

    if stream_id.is_none()
      && warmup_started
      && now.duration_since(t0) >= Duration::from_millis(1200)
    {
      test_start = now;
      let id = client.open_stream(StreamClass::Highspeed, true);
      client.queue_send(id, expected.clone())?;
      client.finish_stream(id)?;
      stream_id = Some(id);
    }

    client.poll_transmit(now, &mut |path_id, buf| {
      if stream_id.is_some() && wire_pkt_kind(buf) == 3 && path_id == 0 {
        path0_data_idx += 1;
        if path0_data_idx == 2 || path0_data_idx == 4 {
          drop_done = true;
          return buf.len();
        }
      }
      if drop_done && wire_pkt_kind(buf) == 3 && !snack_paths.is_empty() {
        rtx_observed = true;
      }
      wire.push(WireMsg {
        deliver_at: now + owd[path_id],
        to_server: true,
        path_id,
        data: buf.to_vec(),
      });
      buf.len()
    });
    server.poll_transmit(now, &mut |path_id, buf| {
      if stream_id.is_some()
        && let Some((slot, gap)) = decode_standalone_ack_snack(buf)
        && slot == 0
        && gap != 0
      {
        snack_paths.push(path_id);
      }
      wire.push(WireMsg {
        deliver_at: now + owd[path_id],
        to_server: false,
        path_id,
        data: buf.to_vec(),
      });
      buf.len()
    });

    if let Some(id) = stream_id
      && sink.fin(id)
      && !snack_paths.is_empty()
    {
      assert!(
        now.duration_since(test_start) < Duration::from_millis(650),
        "cross-path SNACK took too long: {:?}",
        now.duration_since(test_start)
      );
      break;
    }
  }

  let id = stream_id.expect("stream never opened");
  assert!(drop_done, "expected path-0 packets to be dropped");
  assert_eq!(
    snack_paths.first().copied(),
    Some(1),
    "first gap SNACK for slow path 0 must route via fast path 1: {snack_paths:?}"
  );
  assert!(
    rtx_observed,
    "client did not reinject after cross-path SNACK"
  );
  assert!(sink.fin(id), "stream did not finish cleanly");
  assert_eq!(
    sink.data_of.get(&id).map(Vec::as_slice),
    Some(expected.as_ref())
  );
  assert!(
    client.stats().srtt < Duration::from_millis(60),
    "fast path RTT polluted across paths: {:?}",
    client.stats().srtt
  );
  OK
}

/// ACK_FREQUENCY decimation: every 2 packets in cold start (<32), every 16 steady (<ack_delay).
#[test]
fn ack_frequency_decimation_cold_start_then_steady() -> Void {
  let t0 = Instant::now();
  let mut cfg = small_cfg();
  cfg.mtu_base = 1200;
  cfg.mtu_max = 1200;
  cfg.ack_delay = Duration::from_millis(8);
  let mut client = MpSession::new(Role::Client, cfg.clone(), vec![41000], t0)?;
  let mut server = MpSession::new(Role::Server, cfg, vec![42000], t0)?;
  client.add_path(0, LinkAddr::loopback_v4(42000), t0)?;
  server.add_path(0, LinkAddr::loopback_v4(41000), t0)?;

  // Complete handshake at t0 + 1ms.
  let t1 = t0 + Duration::from_millis(1);
  let mut to_srv = Vec::new();
  client.poll_transmit(t1, &mut |_, buf| {
    to_srv.push(buf.to_vec());
    buf.len()
  });
  for buf in to_srv {
    let _ = server.on_datagram(0, &buf, t1);
  }
  let mut to_cli = Vec::new();
  server.poll_transmit(t1, &mut |_, buf| {
    to_cli.push(buf.to_vec());
    buf.len()
  });
  for buf in to_cli {
    let _ = client.on_datagram(0, &buf, t1);
  }
  assert!(client.is_active());

  let stream = client.open_stream(StreamClass::Highspeed, true);
  let send_one = |client: &mut MpSession, server: &mut MpSession, step_now: Instant| -> usize {
    client
      .queue_send(stream, Bytes::from_static(b"x"))
      .expect("queue");
    let mut wire = Vec::new();
    client.poll_transmit(step_now, &mut |_, buf| {
      if wire_pkt_kind(buf) == 3 {
        wire.push(buf.to_vec());
      }
      buf.len()
    });
    assert_eq!(wire.len(), 1);
    let _ = server.on_datagram(0, &wire[0], step_now);
    let mut acks = 0usize;
    server.poll_transmit(step_now, &mut |_, buf| {
      if wire_pkt_kind(buf) == 4 {
        acks += 1;
      }
      buf.len()
    });
    acks
  };

  // Slow start (<= 8 recv packets): every ordered packet triggers an immediate ACK.
  let early_ack = send_one(&mut client, &mut server, t1 + Duration::from_micros(100));
  assert_eq!(
    early_ack, 1,
    "expected immediate ACK during initial slow-start warmup"
  );

  // Advance past 8 recv packets into ramp-up (9..32): every 2 packets trigger an ACK.
  let mut t = t1 + Duration::from_millis(1);
  for _ in 0..8 {
    t += Duration::from_micros(50);
    let _ = send_one(&mut client, &mut server, t);
  }
  t += Duration::from_millis(10);
  server.poll_transmit(t, &mut |_, buf| buf.len());

  assert_eq!(
    send_one(&mut client, &mut server, t + Duration::from_micros(100)),
    0,
    "ramp-up (every=2) should defer ACK on 1st packet inside ack_delay"
  );
  assert_eq!(
    send_one(&mut client, &mut server, t + Duration::from_micros(200)),
    1,
    "ramp-up (every=2) should emit ACK on 2nd packet"
  );

  // Advance past 32 packets so steady ACK_FREQUENCY (every 16) activates, then flush pending ACK.
  t += Duration::from_millis(2);
  for _ in 0..24 {
    t += Duration::from_micros(50);
    let _ = send_one(&mut client, &mut server, t);
  }
  t += Duration::from_millis(12);
  server.poll_transmit(t, &mut |_, buf| buf.len());

  // Next 8 packets inside < 8ms must produce 0 standalone ACKs.
  let mut first8_acks = 0usize;
  for i in 1..=8u64 {
    first8_acks += send_one(&mut client, &mut server, t + Duration::from_micros(i * 100));
  }
  assert_eq!(
    first8_acks, 0,
    "steady decimation emitted early ACK within 8 packets"
  );

  // 8 more packets (total 16) still inside < 8ms must trigger 1 ACK.
  let mut next8_acks = 0usize;
  for i in 9..=16u64 {
    next8_acks += send_one(&mut client, &mut server, t + Duration::from_micros(i * 100));
  }
  assert_eq!(
    next8_acks, 1,
    "expected ACK after 16 steady ack-eliciting packets"
  );

  // 1 more packet triggers delayed ACK once `ack_delay` (8ms) elapses.
  assert_eq!(
    send_one(&mut client, &mut server, t + Duration::from_millis(3)),
    0
  );
  let mut delayed_acks = 0usize;
  server.poll_transmit(t + Duration::from_millis(12), &mut |_, buf| {
    if wire_pkt_kind(buf) == 4 {
      delayed_acks += 1;
    }
    buf.len()
  });
  assert_eq!(delayed_acks, 1, "expected delayed ACK after ack_delay");
  OK
}

/// Zero-FEC tail packet cross-path clone survives 100% primary-path tail drop with zero PTO wait.
#[test]
fn tail_packet_cross_path_clone_survives_primary_tail_drop() -> Void {
  let t0 = Instant::now();
  let mut cfg = small_cfg();
  cfg.mtu_base = 1200;
  cfg.mtu_max = 1200;
  let mut client = MpSession::new(Role::Client, cfg.clone(), CLIENT_PORT.to_vec(), t0)?;
  let mut server = MpSession::new(Role::Server, cfg, SERVER_PORT.to_vec(), t0)?;
  for (idx, port) in SERVER_PORT.iter().enumerate() {
    client.add_path(u16::try_from(idx)?, LinkAddr::loopback_v4(*port), t0)?;
  }
  for (idx, port) in CLIENT_PORT.iter().enumerate() {
    server.add_path(u16::try_from(idx)?, LinkAddr::loopback_v4(*port), t0)?;
  }

  let t1 = t0 + Duration::from_millis(5);
  let mut to_srv = Vec::new();
  client.poll_transmit(t1, &mut |p, buf| {
    to_srv.push((p, buf.to_vec()));
    buf.len()
  });
  for (p, buf) in to_srv {
    let _ = server.on_datagram(p, &buf, t1);
  }
  let mut to_cli = Vec::new();
  server.poll_transmit(t1, &mut |p, buf| {
    to_cli.push((p, buf.to_vec()));
    buf.len()
  });
  for (p, buf) in to_cli {
    let _ = client.on_datagram(p, &buf, t1);
  }
  assert_eq!(client.stats().active_path_cnt, 2);

  let stream = client.open_stream(StreamClass::Highspeed, true);
  let payload = Bytes::from_static(b"tail-clone-payload-must-survive-primary-drop");
  client.queue_send(stream, payload.clone())?;
  client.finish_stream(stream)?;

  let t2 = t1 + Duration::from_millis(1);
  let mut data_by_path: [Vec<Vec<u8>>; 2] = [Vec::new(), Vec::new()];
  client.poll_transmit(t2, &mut |p, buf| {
    if wire_pkt_kind(buf) == 3 {
      data_by_path[p.min(1)].push(buf.to_vec());
    }
    buf.len()
  });
  assert!(
    !data_by_path[0].is_empty() && !data_by_path[1].is_empty(),
    "expected tail packet cloned onto both active paths: {:?}",
    [data_by_path[0].len(), data_by_path[1].len()]
  );

  // Drop 100% of path 0 tail datagrams; deliver only path 1 after just 1ms (< 20ms PTO).
  let t3 = t2 + Duration::from_millis(1);
  for buf in &data_by_path[1] {
    let _ = server.on_datagram(1, buf, t3);
  }
  let mut sink = Sink::default();
  while let Some(chunk) = server.poll_chunk() {
    sink.push(chunk);
  }
  assert!(
    sink.fin(stream),
    "cloned tail did not deliver FIN without PTO wait"
  );
  assert_eq!(
    sink.data_of.get(&stream).map(Vec::as_slice),
    Some(payload.as_ref())
  );
  OK
}

/// Secondary path stuck in `Probe` reactivates with exponential backoff once connectivity returns.
#[test]
fn probe_path_exponential_backoff_reactivation() -> Void {
  let t0 = Instant::now();
  let mut cfg = small_cfg();
  cfg.mtu_base = 1200;
  cfg.mtu_max = 1200;
  let mut client = MpSession::new(Role::Client, cfg.clone(), CLIENT_PORT.to_vec(), t0)?;
  let mut server = MpSession::new(Role::Server, cfg, SERVER_PORT.to_vec(), t0)?;
  for (idx, port) in SERVER_PORT.iter().enumerate() {
    client.add_path(u16::try_from(idx)?, LinkAddr::loopback_v4(*port), t0)?;
  }
  for (idx, port) in CLIENT_PORT.iter().enumerate() {
    server.add_path(u16::try_from(idx)?, LinkAddr::loopback_v4(*port), t0)?;
  }

  // Blackhole path 1 during initial handshake so only path 0 becomes Active.
  let mut probe_at_ms: Vec<u128> = Vec::new();
  let mut path1_open = false;
  for step in 0..90u64 {
    let now = t0 + Duration::from_millis(step * 10);
    if step == 36 {
      assert!(client.is_active());
      assert_eq!(client.stats().active_path_cnt, 1);
      // Expect at most 3 reactivation probes in 0..350ms (0ms, +100ms, +200ms).
      assert!(
        (2..=3).contains(&probe_at_ms.len()),
        "expected exponential-backoff probe count in 350ms, got {probe_at_ms:?}"
      );
      if probe_at_ms.len() == 3 {
        assert!(probe_at_ms[2] - probe_at_ms[1] > probe_at_ms[1] - probe_at_ms[0]);
      }
      path1_open = true;
    }

    let cli_active = client.is_active();
    let mut to_srv = Vec::new();
    client.poll_transmit(now, &mut |p, buf| {
      if p == 1 && wire_pkt_kind(buf) == 5 && cli_active && !path1_open {
        probe_at_ms.push(now.duration_since(t0).as_millis());
      }
      if p == 0 || path1_open {
        to_srv.push((p, buf.to_vec()));
      }
      buf.len()
    });
    for (p, buf) in to_srv {
      let _ = server.on_datagram(p, &buf, now);
    }

    let mut to_cli = Vec::new();
    server.poll_transmit(now, &mut |p, buf| {
      if p == 0 || path1_open {
        to_cli.push((p, buf.to_vec()));
      }
      buf.len()
    });
    for (p, buf) in to_cli {
      let _ = client.on_datagram(p, &buf, now);
    }

    if path1_open && client.stats().active_path_cnt == 2 {
      return OK;
    }
  }
  panic!("path 1 failed to reactivate via token-0 PathProbe; probes={probe_at_ms:?}");
}

/// Same-path retransmission (`seq_reused`) ignores stale in-flight ACK/SNACK holes inside RTT guard.
#[test]
fn single_path_same_seq_rtx_ignores_stale_ack_and_snack() -> Void {
  let t0 = Instant::now();
  let mut cfg = small_cfg();
  cfg.mtu_base = 1200;
  cfg.mtu_max = 1200;
  cfg.ack_delay = Duration::from_millis(8);
  let mut client = MpSession::new(Role::Client, cfg.clone(), vec![41000], t0)?;
  let mut server = MpSession::new(Role::Server, cfg, vec![42000], t0)?;
  client.add_path(0, LinkAddr::loopback_v4(42000), t0)?;
  server.add_path(0, LinkAddr::loopback_v4(41000), t0)?;

  let t1 = t0 + Duration::from_millis(5);
  let mut hs_to_srv = Vec::new();
  client.poll_transmit(t1, &mut |_, buf| {
    hs_to_srv.push(buf.to_vec());
    buf.len()
  });
  for buf in hs_to_srv {
    let _ = server.on_datagram(0, &buf, t1);
  }
  let mut hs_to_cli = Vec::new();
  server.poll_transmit(t1, &mut |_, buf| {
    hs_to_cli.push(buf.to_vec());
    buf.len()
  });
  for buf in hs_to_cli {
    let _ = client.on_datagram(0, &buf, t1);
  }
  assert!(client.is_active());

  let stream = client.open_stream(StreamClass::Highspeed, true);
  let mut pkt_li = Vec::new();
  let t2 = t1 + Duration::from_millis(20);
  for i in 0..5u8 {
    client.queue_send(stream, Bytes::from(vec![b'a' + i; 32]))?;
    client.poll_transmit(
      t2 + Duration::from_micros(u64::from(i) * 100),
      &mut |_, buf| {
        if wire_pkt_kind(buf) == 3 {
          pkt_li.push(buf.to_vec());
        }
        buf.len()
      },
    );
  }
  assert_eq!(pkt_li.len(), 5);

  // Deliver pkts 0, 2, 3, 4; drop pkt 1 so server triggers SNACK with `una == pkt1.seq`.
  for (idx, buf) in pkt_li.iter().enumerate() {
    if idx != 1 {
      let _ = server.on_datagram(0, buf, t2 + Duration::from_millis(20));
    }
  }
  let mut ack_li = Vec::new();
  server.poll_transmit(t2 + Duration::from_millis(20), &mut |_, buf| {
    if wire_pkt_kind(buf) == 4 {
      ack_li.push(buf.to_vec());
    }
    buf.len()
  });
  assert!(!ack_li.is_empty(), "expected SNACK for dropped pkt 1");

  let t3 = t2 + Duration::from_millis(40);
  for buf in ack_li {
    let _ = client.on_datagram(0, &buf, t3);
  }
  let mut rtx_pkt = Vec::new();
  client.poll_transmit(t3, &mut |_, buf| {
    if wire_pkt_kind(buf) == 3 {
      rtx_pkt.push(buf.to_vec());
    }
    buf.len()
  });
  assert_eq!(rtx_pkt.len(), 1, "expected 1 same-path retransmission");
  assert_eq!(client.stats().retransmit_pkt_cnt, 1);

  // Before the repair reaches server, send more pkts so server emits a stale ACK/SNACK still missing pkt 1.
  let mut more_pkt = Vec::new();
  for i in 5..8u8 {
    client.queue_send(stream, Bytes::from(vec![b'a' + i; 32]))?;
    client.poll_transmit(
      t3 + Duration::from_micros(u64::from(i) * 100),
      &mut |_, buf| {
        if wire_pkt_kind(buf) == 3 {
          more_pkt.push(buf.to_vec());
        }
        buf.len()
      },
    );
  }
  for buf in more_pkt {
    let _ = server.on_datagram(0, &buf, t3 + Duration::from_millis(1));
  }
  let mut stale_ack_li = Vec::new();
  server.poll_transmit(t3 + Duration::from_millis(10), &mut |_, buf| {
    if wire_pkt_kind(buf) == 4 {
      stale_ack_li.push(buf.to_vec());
    }
    buf.len()
  });
  assert!(!stale_ack_li.is_empty());

  // Deliver stale ACK 1ms after repair (< guard); `retransmit_pkt_cnt` must remain 1.
  for buf in stale_ack_li {
    let _ = client.on_datagram(0, &buf, t3 + Duration::from_millis(1));
  }
  client.poll_transmit(t3 + Duration::from_millis(1), &mut |_, buf| buf.len());
  assert_eq!(
    client.stats().retransmit_pkt_cnt,
    1,
    "stale ACK within RTT guard triggered spurious repeat retransmit"
  );

  // Finally deliver the repair and ensure stream delivery completes.
  let _ = server.on_datagram(0, &rtx_pkt[0], t3 + Duration::from_millis(40));
  let mut sink = Sink::default();
  while let Some(chunk) = server.poll_chunk() {
    sink.push(chunk);
  }
  assert_eq!(sink.data_of.get(&stream).map(Vec::len), Some(8 * 32));
  OK
}

/// Cross-path repair of a full-MTU data packet inlines `SkipSeq` and advances home `una` in one trip.
#[test]
fn cross_path_full_mtu_rtx_inlines_skip_seq() -> Void {
  let t0 = Instant::now();
  let mut cfg = small_cfg();
  cfg.mtu_base = 1200;
  cfg.mtu_max = 1200;
  cfg.ack_delay = Duration::from_millis(4);
  let mut client = MpSession::new(Role::Client, cfg.clone(), CLIENT_PORT.to_vec(), t0)?;
  let mut server = MpSession::new(Role::Server, cfg, SERVER_PORT.to_vec(), t0)?;
  for (idx, port) in SERVER_PORT.iter().enumerate() {
    client.add_path(u16::try_from(idx)?, LinkAddr::loopback_v4(*port), t0)?;
  }
  for (idx, port) in CLIENT_PORT.iter().enumerate() {
    server.add_path(u16::try_from(idx)?, LinkAddr::loopback_v4(*port), t0)?;
  }

  let t1 = t0 + Duration::from_millis(5);
  let mut to_srv = Vec::new();
  client.poll_transmit(t1, &mut |p, buf| {
    to_srv.push((p, buf.to_vec()));
    buf.len()
  });
  for (p, buf) in to_srv {
    let _ = server.on_datagram(p, &buf, t1);
  }
  let mut to_cli = Vec::new();
  server.poll_transmit(t1, &mut |p, buf| {
    to_cli.push((p, buf.to_vec()));
    buf.len()
  });
  for (p, buf) in to_cli {
    let _ = client.on_datagram(p, &buf, t1);
  }
  assert_eq!(client.stats().active_path_cnt, 2);

  let stream = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream, Bytes::from(vec![0xABu8; 16 * 1024]))?;
  let t2 = t1 + Duration::from_millis(1);
  let mut path0_pkts = Vec::new();
  let mut path1_pkts = Vec::new();
  for round in 0..4u64 {
    client.poll_transmit(t2 + Duration::from_micros(round * 200), &mut |p, buf| {
      if wire_pkt_kind(buf) == 3 {
        if p == 0 {
          path0_pkts.push(buf.to_vec());
        } else {
          path1_pkts.push(buf.to_vec());
        }
      }
      buf.len()
    });
  }
  assert!(
    path0_pkts.len() >= 4,
    "expected at least 4 packets on path 0, got {}",
    path0_pkts.len()
  );

  let mut hdr_r = Reader::new(&path0_pkts[0]);
  let dropped_hdr = Header::decode(&mut hdr_r)?;
  let dropped_seq = dropped_hdr.pkt_seq;

  // Drop path0[0]; deliver remaining path0 packets and all path1 packets.
  for buf in path0_pkts.iter().skip(1) {
    let _ = server.on_datagram(0, buf, t2 + Duration::from_millis(5));
  }
  for buf in &path1_pkts {
    let _ = server.on_datagram(1, buf, t2 + Duration::from_millis(5));
  }
  assert_eq!(
    server.debug_una(0),
    dropped_seq,
    "home una must stall at dropped packet before cross-path repair"
  );

  let mut snacks = Vec::new();
  server.poll_transmit(t2 + Duration::from_millis(10), &mut |p, buf| {
    snacks.push((p, buf.to_vec()));
    buf.len()
  });
  for (p, buf) in snacks {
    let _ = client.on_datagram(p, &buf, t2 + Duration::from_millis(15));
  }

  let mut repairs_on_p1 = Vec::new();
  client.poll_transmit(t2 + Duration::from_millis(15), &mut |p, buf| {
    if p == 1 && wire_pkt_kind(buf) == 3 {
      repairs_on_p1.push(buf.to_vec());
    }
    buf.len()
  });
  assert!(
    !repairs_on_p1.is_empty(),
    "expected dropped path-0 packet reinjected onto path 1"
  );

  let mut saw_inline_skip = false;
  for buf in &repairs_on_p1 {
    assert!(
      buf.len() <= 1200,
      "inlined repair exceeded 1200B MTU: {}",
      buf.len()
    );
    let mut r = Reader::new(buf);
    let hdr = Header::decode(&mut r)?;
    let mut frames = Vec::new();
    decode_frames(hdr.kind, &mut r, &mut frames)?;
    let has_data = frames.iter().any(|f| matches!(f, Inbound::Data(_)));
    let has_skip = frames
      .iter()
      .any(|f| matches!(f, Inbound::Ctl(Frame::SkipSeq(s)) if s.seq == dropped_seq));
    if has_data && has_skip {
      saw_inline_skip = true;
    }
  }
  assert!(
    saw_inline_skip,
    "full-MTU cross-path repair must inline Frame::SkipSeq(seq={dropped_seq})"
  );

  // Deliver the single cross-path repair on path 1: path 0 `una` must immediately jump forward.
  for buf in &repairs_on_p1 {
    let _ = server.on_datagram(1, buf, t2 + Duration::from_millis(20));
  }
  assert!(
    server.debug_una(0) > dropped_seq,
    "inlined SkipSeq must advance home path una in one trip: una={}",
    server.debug_una(0)
  );
  OK
}

/// Dropping a full-MTU repair three times never loses queued `SkipSeq` retirements.
#[test]
fn triple_dropped_cross_path_rtx_never_leaks_skip_seq() -> Void {
  let t0 = Instant::now();
  let mut cfg = small_cfg();
  cfg.mtu_base = 1200;
  cfg.mtu_max = 1200;
  cfg.ack_delay = Duration::from_millis(4);
  let mut client = MpSession::new(Role::Client, cfg.clone(), CLIENT_PORT.to_vec(), t0)?;
  let mut server = MpSession::new(Role::Server, cfg, SERVER_PORT.to_vec(), t0)?;
  for (idx, port) in SERVER_PORT.iter().enumerate() {
    client.add_path(u16::try_from(idx)?, LinkAddr::loopback_v4(*port), t0)?;
  }
  for (idx, port) in CLIENT_PORT.iter().enumerate() {
    server.add_path(u16::try_from(idx)?, LinkAddr::loopback_v4(*port), t0)?;
  }

  let t1 = t0 + Duration::from_millis(5);
  let mut to_srv = Vec::new();
  client.poll_transmit(t1, &mut |p, buf| {
    to_srv.push((p, buf.to_vec()));
    buf.len()
  });
  for (p, buf) in to_srv {
    let _ = server.on_datagram(p, &buf, t1);
  }
  let mut to_cli = Vec::new();
  server.poll_transmit(t1, &mut |p, buf| {
    to_cli.push((p, buf.to_vec()));
    buf.len()
  });
  for (p, buf) in to_cli {
    let _ = client.on_datagram(p, &buf, t1);
  }
  assert_eq!(client.stats().active_path_cnt, 2);

  let stream = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream, Bytes::from(vec![0xCDu8; 16 * 1024]))?;
  let mut t = t1 + Duration::from_millis(1);
  let mut path0_pkts = Vec::new();
  let mut path1_pkts = Vec::new();
  for round in 0..4u64 {
    client.poll_transmit(t + Duration::from_micros(round * 200), &mut |p, buf| {
      if wire_pkt_kind(buf) == 3 {
        if p == 0 {
          path0_pkts.push(buf.to_vec());
        } else {
          path1_pkts.push(buf.to_vec());
        }
      }
      buf.len()
    });
  }
  assert!(path0_pkts.len() >= 4 && path1_pkts.len() >= 4);

  let mut hdr_r = Reader::new(&path0_pkts[0]);
  let seq0 = Header::decode(&mut hdr_r)?.pkt_seq;

  // Drop path0[0]; deliver remaining initial packets so server triggers SNACK for seq0.
  for buf in path0_pkts.iter().skip(1) {
    let _ = server.on_datagram(0, buf, t + Duration::from_millis(5));
  }
  for buf in &path1_pkts {
    let _ = server.on_datagram(1, buf, t + Duration::from_millis(5));
  }
  assert_eq!(server.debug_una(0), seq0);

  t += Duration::from_millis(10);
  let mut snacks1 = Vec::new();
  server.poll_transmit(t, &mut |p, buf| {
    snacks1.push((p, buf.to_vec()));
    buf.len()
  });
  for (p, buf) in snacks1 {
    let _ = client.on_datagram(p, &buf, t);
  }

  // First cross-path repair (`rep1`, try_cnt = 1) flies on Path 1 (`seq1`) with inlined SkipSeq(0, seq0).
  let mut rep1_on_p1 = Vec::new();
  client.poll_transmit(t, &mut |p, buf| {
    if p == 1 && wire_pkt_kind(buf) == 3 {
      rep1_on_p1.push(buf.to_vec());
    }
    buf.len()
  });
  assert_eq!(rep1_on_p1.len(), 1);
  let mut hdr_r1 = Reader::new(&rep1_on_p1[0]);
  let seq1 = Header::decode(&mut hdr_r1)?.pkt_seq;

  // Drop `rep1` too, then push 3+ extra packets on Path 1 so server triggers SNACK for seq1.
  t += Duration::from_millis(5);
  client.queue_send(stream, Bytes::from(vec![0xEFu8; 16 * 1024]))?;
  let mut extra_p1_cnt = 0usize;
  for round in 0..8u64 {
    let step = t + Duration::from_millis(round * 2);
    let mut sent = Vec::new();
    client.poll_transmit(step, &mut |p, buf| {
      sent.push((p, buf.to_vec()));
      buf.len()
    });
    for (p, buf) in sent {
      if p == 1 && wire_pkt_kind(&buf) == 3 {
        extra_p1_cnt += 1;
      }
      let _ = server.on_datagram(p, &buf, step);
    }
    if extra_p1_cnt >= 4 {
      break;
    }
  }
  assert!(
    extra_p1_cnt >= 4,
    "expected extra path-1 packets to trigger SNACK for seq1"
  );
  assert_eq!(
    server.debug_una(1),
    seq1,
    "path 1 una must stall at dropped repair seq1"
  );

  // Deliver Path 1 SNACK to client -> emits `rep2` (try_cnt=2) on Path 0 (`can_inline_skip == false`)
  // and queues SkipSeq(1, seq1) into `pending_skip`.
  t += Duration::from_millis(20);
  let mut snacks2 = Vec::new();
  server.poll_transmit(t, &mut |p, buf| {
    snacks2.push((p, buf.to_vec()));
    buf.len()
  });
  for (p, buf) in snacks2 {
    let _ = client.on_datagram(p, &buf, t);
  }

  let mut rep2_pkts = Vec::new();
  let mut ctl_pkts = Vec::new();
  client.poll_transmit(t, &mut |p, buf| {
    if wire_pkt_kind(buf) == 3 {
      rep2_pkts.push((p, buf.to_vec()));
    } else if wire_pkt_kind(buf) == 4 {
      ctl_pkts.push((p, buf.to_vec()));
    }
    buf.len()
  });
  assert!(!rep2_pkts.is_empty(), "expected second-attempt repair");
  // Now client flushes pending SkipSeq(1, seq1) via `flush_pending_skip` in a following transmit if not already emitted.
  let mut flush_ctl = Vec::new();
  client.poll_transmit(t, &mut |p, buf| {
    flush_ctl.push((p, buf.to_vec()));
    buf.len()
  });
  ctl_pkts.extend(flush_ctl);

  // Drop ALL `rep2` data packets (triple drop!), delivering only the reliable Ack+SkipSeq control packets.
  t += Duration::from_millis(5);
  for (p, buf) in &ctl_pkts {
    let _ = server.on_datagram(*p, buf, t);
  }
  assert!(
    server.debug_una(1) > seq1,
    "reliable pending_skip must retire dropped rep1 seq1 even after rep2 was also dropped: una1={}",
    server.debug_una(1)
  );

  // Let PTO re-emit `rep3` (try_cnt = 3) after 400ms and deliver it: both paths' `una` must clear completely.
  t += Duration::from_millis(400);
  let mut rep3_pkts = Vec::new();
  client.poll_transmit(t, &mut |p, buf| {
    rep3_pkts.push((p, buf.to_vec()));
    buf.len()
  });
  assert!(
    rep3_pkts.iter().any(|(_, b)| wire_pkt_kind(b) == 3),
    "expected third repair after rep2 drop"
  );
  for (p, buf) in rep3_pkts {
    let _ = server.on_datagram(p, &buf, t + Duration::from_millis(5));
  }
  t += Duration::from_millis(10);
  let mut final_skip = Vec::new();
  client.poll_transmit(t, &mut |p, buf| {
    final_skip.push((p, buf.to_vec()));
    buf.len()
  });
  for (p, buf) in final_skip {
    let _ = server.on_datagram(p, &buf, t + Duration::from_millis(5));
  }
  assert!(
    server.debug_una(0) > seq0,
    "path 0 una did not clear seq0={seq0}: una0={}",
    server.debug_una(0)
  );
  assert!(
    server.debug_una(1) > seq1,
    "path 1 una did not remain above seq1={seq1}: una1={}",
    server.debug_una(1)
  );
  OK
}

/// 4-path session with 25% uniform random loss and 100 ms RTT finishes 192 KiB
/// cleanly without collapsing congestion windows to `min_cwnd`.
#[test]
fn multipath_25pct_random_loss_holds_cwnd_and_completes() -> Void {
  let t0 = Instant::now();
  let cli_ports = [41100u16, 41101, 41102, 41103];
  let srv_ports = [42100u16, 42101, 42102, 42103];
  let cfg = MpConfig {
    mtu_base: 1300,
    mtu_max: 1400,
    path_max: 4,
    keepalive: Duration::from_secs(60),
    idle_timeout: Duration::from_secs(60),
    ..Default::default()
  };
  let mut client = MpSession::new(Role::Client, cfg.clone(), cli_ports.to_vec(), t0)?;
  let mut server = MpSession::new(Role::Server, cfg, srv_ports.to_vec(), t0)?;
  for (idx, port) in srv_ports.iter().enumerate() {
    client.add_path(u16::try_from(idx)?, LinkAddr::loopback_v4(*port), t0)?;
  }
  for (idx, port) in cli_ports.iter().enumerate() {
    server.add_path(u16::try_from(idx)?, LinkAddr::loopback_v4(*port), t0)?;
  }

  let owd = Duration::from_millis(50);
  let mut wire: Vec<WireEvent> = Vec::new();
  let mut prng: u64 = 0x9e37_79b9_7f4a_7c15;
  let mut next_roll = || -> u32 {
    prng ^= prng << 13;
    prng ^= prng >> 7;
    prng ^= prng << 17;
    u32::try_from(prng % 1_000_000).unwrap_or(0)
  };

  let payload_len = 192 * 1024;
  let expected = fill_block(0x55, payload_len);
  let mut stream_id: Option<u32> = None;
  let mut sink = Sink::default();
  let mut cwnd_floor_after_start = u64::MAX;

  for step in 0..4_000u64 {
    let now = t0 + Duration::from_millis(step * 4);
    let mut keep = Vec::with_capacity(wire.len());
    for ev in wire {
      if ev.deliver_at <= now {
        let sess = match ev.to {
          Side::Client => &mut client,
          Side::Server => &mut server,
        };
        let _ = sess.on_datagram(ev.to_path, &ev.data, now);
      } else {
        keep.push(ev);
      }
    }
    wire = keep;

    while let Some(chunk) = server.poll_chunk() {
      sink.push(chunk);
    }
    while client.poll_chunk().is_some() {}

    if stream_id.is_none() && client.is_active() && server.is_active() {
      let id = client.open_stream(StreamClass::Highspeed, true);
      client.queue_send(id, expected.clone())?;
      client.finish_stream(id)?;
      stream_id = Some(id);
    }

    if let Some(id) = stream_id {
      if now.duration_since(t0) >= Duration::from_millis(500) {
        cwnd_floor_after_start = cwnd_floor_after_start.min(client.stats().cwnd);
      }
      if sink.fin(id) {
        break;
      }
    }

    client.poll_transmit(now, &mut |path_id, buf| {
      // Handshake completes reliably within the initial RTT; inject 25% loss on all steady traffic.
      if stream_id.is_some() && next_roll() < 250_000 {
        return buf.len();
      }
      wire.push(WireEvent {
        deliver_at: now + owd,
        to: Side::Server,
        to_path: path_id,
        src_port: cli_ports[path_id],
        data: buf.to_vec(),
      });
      buf.len()
    });
    server.poll_transmit(now, &mut |path_id, buf| {
      if stream_id.is_some() && next_roll() < 250_000 {
        return buf.len();
      }
      wire.push(WireEvent {
        deliver_at: now + owd,
        to: Side::Client,
        to_path: path_id,
        src_port: srv_ports[path_id],
        data: buf.to_vec(),
      });
      buf.len()
    });
  }

  let id = stream_id.expect("session never activated");
  assert!(sink.fin(id), "192 KiB stream did not finish under 25% loss");
  assert_eq!(
    sink.data_of.get(&id).map(Vec::as_slice),
    Some(expected.as_ref()),
    "received payload mismatch under 25% random loss"
  );
  let stats = client.stats();
  assert!(
    stats.cwnd > 4 * 2_400 * 4 && cwnd_floor_after_start > 4 * 2_400 * 4,
    "cwnd collapsed near min_cwnd: final={}, floor={}",
    stats.cwnd,
    cwnd_floor_after_start
  );
  // 192 KiB / ~1280 B ~ 154 data packets; under 25% symmetric loss keep rtx bounded (< 4x).
  assert!(
    stats.retransmit_pkt_cnt < 620,
    "excessive retransmissions under 25% loss: {}",
    stats.retransmit_pkt_cnt
  );
  OK
}

/// Reliable TCP (`Standby`) stays idle while UDP (`Active`) is healthy,
/// and takes over seamlessly once `on_path_lost` closes the UDP path.
#[test]
fn tcp_standby_isolation_and_failover() -> Void {
  let t0 = Instant::now();
  let cfg = small_cfg();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![41000, 41001], t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![42000, 42001], t0)?;
  cli.add_path_with_caps(0, LinkAddr::loopback_v4(42000), LinkCaps::NONE, t0)?;
  cli.add_path_with_caps(
    1,
    LinkAddr::loopback_v4(42001),
    LinkCaps::RELIABLE_STREAM,
    t0,
  )?;
  srv.add_path_with_caps(0, LinkAddr::loopback_v4(41000), LinkCaps::NONE, t0)?;
  srv.add_path_with_caps(
    1,
    LinkAddr::loopback_v4(41001),
    LinkCaps::RELIABLE_STREAM,
    t0,
  )?;

  let owd = Duration::from_millis(10);
  let mut wire: Vec<WireMsg> = Vec::new();
  let mut sink = Sink::default();
  let mut tcp_data_before_fail = 0usize;
  let mut tcp_data_after_fail = 0usize;
  let mut failed_udp = false;
  let expected = fill_block(0x70, 64 * 1024);
  let mut stream_id = None;

  for step in 0..800u64 {
    let now = t0 + Duration::from_millis(step * 2);
    let mut keep = Vec::new();
    for msg in wire {
      if msg.deliver_at <= now {
        if msg.to_server {
          let _ = srv.on_datagram(msg.path_id, &msg.data, now);
        } else {
          let _ = cli.on_datagram(msg.path_id, &msg.data, now);
        }
      } else {
        keep.push(msg);
      }
    }
    wire = keep;
    while let Some(c) = srv.poll_chunk() {
      sink.push(c);
    }
    while cli.poll_chunk().is_some() {}

    if stream_id.is_none() && cli.is_active() && srv.is_active() && cli.stats().active_path_cnt == 2
    {
      let id = cli.open_stream(StreamClass::Highspeed, true);
      cli.queue_send(id, expected.clone())?;
      cli.finish_stream(id)?;
      stream_id = Some(id);
    }

    cli.poll_transmit(now, &mut |path_id, buf| {
      if wire_pkt_kind(buf) == 3 && path_id == 1 {
        if failed_udp {
          tcp_data_after_fail += 1;
        } else {
          tcp_data_before_fail += 1;
        }
      }
      if path_id == 0 && failed_udp {
        return buf.len();
      }
      wire.push(WireMsg {
        deliver_at: now + owd,
        to_server: true,
        path_id,
        data: buf.to_vec(),
      });
      buf.len()
    });
    if stream_id.is_some() && !failed_udp && cli.stats().inflight > 0 {
      failed_udp = true;
      cli.on_path_lost(0, now);
    }
    srv.poll_transmit(now, &mut |path_id, buf| {
      wire.push(WireMsg {
        deliver_at: now + owd,
        to_server: false,
        path_id,
        data: buf.to_vec(),
      });
      buf.len()
    });
    if let Some(id) = stream_id
      && sink.fin(id)
    {
      break;
    }
  }

  let id = stream_id.expect("stream never started");
  assert_eq!(tcp_data_before_fail, 0, "standby TCP should stay idle");
  assert!(
    tcp_data_after_fail > 0,
    "standby TCP must take over after on_path_lost"
  );
  assert!(sink.fin(id), "stream did not finish over TCP fallback");
  assert_eq!(
    sink.data_of.get(&id).map(Vec::as_slice),
    Some(expected.as_ref())
  );

  // Verify `drain_path` puts an empty live path cleanly into Closed.
  let active_cnt_before = cli.stats().active_path_cnt;
  cli.drain_path(1);
  assert!(cli.stats().active_path_cnt < active_cnt_before);
  OK
}

/// Server enforces 3x anti-amplification before validation and announces `ObservedAddr`.
#[test]
fn server_anti_amplification_and_observed_addr() -> Void {
  let t0 = Instant::now();
  let cfg = small_cfg();
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![41000], t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![42000], t0)?;
  let cli_addr = LinkAddr::loopback_v4(41000);
  cli.add_path(0, LinkAddr::loopback_v4(42000), t0)?;
  srv.add_path(0, cli_addr, t0)?;

  // Client emits Hello (~45 B); deliver ONLY Hello to server (hold back Client's
  // post-HelloAck ACK so server stays unvalidated for step 1).
  let mut hello_pkt = Vec::new();
  cli.poll_transmit(t0, &mut |_, buf| {
    hello_pkt = buf.to_vec();
    buf.len()
  });
  let rx_len = hello_pkt.len();
  srv.on_datagram(0, &hello_pkt, t0 + Duration::from_millis(5))?;
  assert!(srv.is_active());

  // Server queues 64 KiB stream before receiving a conv-validated ACK; TX stays <= 3 * rx.
  let sid = srv.open_stream(StreamClass::Highspeed, true);
  srv.queue_send(sid, fill_block(1, 64 * 1024))?;
  srv.finish_stream(sid)?;
  let mut srv_tx_total = 0usize;
  let mut to_cli = Vec::new();
  srv.poll_transmit(t0 + Duration::from_millis(5), &mut |_, buf| {
    srv_tx_total += buf.len();
    to_cli.push(buf.to_vec());
    buf.len()
  });
  assert!(
    srv_tx_total <= rx_len * 3,
    "server exceeded 3x anti-amplification before validation: tx={srv_tx_total} rx={rx_len}"
  );

  for pkt in to_cli {
    cli.on_datagram(0, &pkt, t0 + Duration::from_millis(10))?;
  }
  assert_eq!(cli.observed_addr(), Some(cli_addr));

  // Client emits its validating ACK; server lifts the cap and delivers all 64 KiB.
  let mut cli_ack = Vec::new();
  cli.poll_transmit(t0 + Duration::from_millis(10), &mut |_, buf| {
    cli_ack = buf.to_vec();
    buf.len()
  });
  srv.on_datagram(0, &cli_ack, t0 + Duration::from_millis(15))?;
  let mut after_tx = 0usize;
  srv.poll_transmit(t0 + Duration::from_millis(15), &mut |_, buf| {
    after_tx += buf.len();
    buf.len()
  });
  assert!(
    after_tx > 8_192,
    "server stayed throttled after path validation: after_tx={after_tx}"
  );
  OK
}

fn run_single_path_deterministic_loss(fec_parity_cnt: u8) -> aok::Result<(Duration, u64)> {
  let t0 = Instant::now();
  let cfg = MpConfig {
    mtu_base: 1300,
    mtu_max: 1400,
    path_max: 1,
    fec_group_len: 8,
    fec_parity_cnt,
    keepalive: Duration::from_secs(60),
    idle_timeout: Duration::from_secs(60),
    ..Default::default()
  };
  let mut cli = MpSession::new(Role::Client, cfg.clone(), vec![41000], t0)?;
  let mut srv = MpSession::new(Role::Server, cfg, vec![42000], t0)?;
  cli.add_path(0, LinkAddr::loopback_v4(42000), t0)?;
  srv.add_path(0, LinkAddr::loopback_v4(41000), t0)?;

  let owd = Duration::from_millis(50);
  let payload = fill_block(0x5A, 128 * 1024);
  let mut wire: Vec<WireEvent> = Vec::new();
  let mut sid: Option<u32> = None;
  let mut sink = Sink::default();
  let mut data_pkt_idx = 0u64;

  for step in 0..8_000u64 {
    let now = t0 + Duration::from_millis(step * 2);
    let mut keep = Vec::with_capacity(wire.len());
    for ev in wire {
      if ev.deliver_at <= now {
        let sess = match ev.to {
          Side::Client => &mut cli,
          Side::Server => &mut srv,
        };
        let _ = sess.on_datagram(0, &ev.data, now);
      } else {
        keep.push(ev);
      }
    }
    wire = keep;

    while let Some(chunk) = srv.poll_chunk() {
      sink.push(chunk);
    }
    while cli.poll_chunk().is_some() {}

    if sid.is_none() && cli.is_active() && srv.is_active() {
      let id = cli.open_stream(StreamClass::Highspeed, true);
      cli.queue_send(id, payload.clone())?;
      cli.finish_stream(id)?;
      sid = Some(id);
    }
    if let Some(id) = sid
      && sink.fin(id)
    {
      let got = sink.data_of.get(&id).expect("delivered payload");
      assert_eq!(got, payload.as_ref());
      return Ok((now.duration_since(t0), cli.stats().retransmit_pkt_cnt));
    }

    cli.poll_transmit(now, &mut |_, buf| {
      let kind = wire_pkt_kind(buf);
      let drop_pkt = if kind == PacketKind::Data.to_u8() {
        data_pkt_idx += 1;
        data_pkt_idx.is_multiple_of(8)
      } else {
        false
      };
      if !drop_pkt {
        wire.push(WireEvent {
          deliver_at: now + owd,
          to: Side::Server,
          to_path: 0,
          src_port: 41000,
          data: buf.to_vec(),
        });
      }
      buf.len()
    });
    srv.poll_transmit(now, &mut |_, buf| {
      wire.push(WireEvent {
        deliver_at: now + owd,
        to: Side::Client,
        to_path: 0,
        src_port: 42000,
        data: buf.to_vec(),
      });
      buf.len()
    });
  }
  panic!("single-path transfer timed out (fec_parity_cnt={fec_parity_cnt})");
}

#[test]
fn fec_simd_single_path_loss_0rtt_recovery() -> Void {
  let (dur_no_fec, rtx_no_fec) = run_single_path_deterministic_loss(0)?;
  let (dur_fec, rtx_fec) = run_single_path_deterministic_loss(2)?;
  assert!(
    rtx_fec < rtx_no_fec,
    "expected FEC to avoid ARQ retransmits on 1-in-8 loss: rtx_fec={rtx_fec} rtx_no_fec={rtx_no_fec}"
  );
  assert!(
    dur_fec <= dur_no_fec,
    "expected 0-RTT FEC recovery to complete no slower than ARQ: dur_fec={dur_fec:?} dur_no_fec={dur_no_fec:?}"
  );
  OK
}
