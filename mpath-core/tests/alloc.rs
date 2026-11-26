use std::{
  alloc::{GlobalAlloc, Layout, System},
  cell::Cell,
  time::{Duration, Instant},
};

use aok::{OK, Void};
use bytes::{Bytes, BytesMut};
use mpath_codec::Writer;
use mpath_core::{
  MpConfig, MpSession, Role, StreamClass, TxSink,
  wire::{DataFrame, FLAG_FIN, FLAG_UNORDERED_OK, Header, PacketKind},
};
use mpath_link::{LinkAddr, LinkKind};

thread_local! {
  static ALLOC_CNT: Cell<usize> = const { Cell::new(0) };
}

struct Counting;

// SAFETY: forwards every allocator call unchanged to `System` while counting heap allocations.
unsafe impl GlobalAlloc for Counting {
  unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
    ALLOC_CNT.with(|cnt| cnt.set(cnt.get() + 1));
    // SAFETY: caller upholds `GlobalAlloc` contract.
    unsafe { System.alloc(layout) }
  }

  unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
    // SAFETY: caller upholds `GlobalAlloc` contract.
    unsafe { System.dealloc(ptr, layout) }
  }

  unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
    ALLOC_CNT.with(|cnt| cnt.set(cnt.get() + 1));
    // SAFETY: caller upholds `GlobalAlloc` contract.
    unsafe { System.realloc(ptr, layout, new_size) }
  }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

const STEP: Duration = Duration::from_millis(1);

struct RingSink {
  slot_li: Vec<Vec<u8>>,
  used_li: Vec<usize>,
  cnt: usize,
}

impl RingSink {
  fn new(slot_cnt: usize) -> Self {
    Self {
      slot_li: (0..slot_cnt).map(|_| vec![0u8; 2048]).collect(),
      used_li: vec![0; slot_cnt],
      cnt: 0,
    }
  }

  fn reset(&mut self) {
    self.cnt = 0;
  }
}

impl TxSink for RingSink {
  fn acquire(&mut self, _path_id: usize, cap: usize) -> Option<&mut [u8]> {
    let slot = self.slot_li.get_mut(self.cnt)?;
    if slot.len() < cap {
      return None;
    }
    Some(&mut slot[..cap])
  }

  fn commit(&mut self, _path_id: usize, len: usize) -> bool {
    self.used_li[self.cnt] = len;
    self.cnt += 1;
    true
  }
}

fn loopback_addr(port: u16) -> LinkAddr {
  let mut addr = LinkAddr::unspec(LinkKind::UdpV4);
  addr.ip[12..16].copy_from_slice(&[127, 0, 0, 1]);
  addr.port_hint = port;
  addr
}

fn pump_into(
  src: &mut MpSession,
  dst: &mut MpSession,
  sink: &mut RingSink,
  rx_arena: &mut BytesMut,
  now: Instant,
  drop_every: usize,
  pkt_counter: &mut usize,
) {
  sink.reset();
  src.poll_transmit_into(now, sink);
  for (slot, &len) in sink.slot_li.iter().zip(&sink.used_li).take(sink.cnt) {
    *pkt_counter += 1;
    if drop_every > 0 && (*pkt_counter).is_multiple_of(drop_every) {
      continue;
    }
    let pkt = &slot[..len];
    rx_arena.extend_from_slice(pkt);
    let frozen = rx_arena.split().freeze();
    let _ = dst.on_datagram_bytes(0, frozen, now);
  }
}

fn setup_pair(mut now: Instant) -> (MpSession, MpSession, Instant) {
  let cli_addr = loopback_addr(41001);
  let srv_addr = loopback_addr(41002);
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![41001], now)
    .expect("client session init");
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41002], now)
    .expect("server session init");
  cli.add_path(0, srv_addr, now).expect("client add_path");
  srv.add_path(0, cli_addr, now).expect("server add_path");

  let mut sink = RingSink::new(256);
  let mut rx_arena = BytesMut::with_capacity(512 * 1024);
  let mut counter = 0usize;
  for _ in 0..64 {
    now += STEP;
    pump_into(
      &mut cli,
      &mut srv,
      &mut sink,
      &mut rx_arena,
      now,
      0,
      &mut counter,
    );
    pump_into(
      &mut srv,
      &mut cli,
      &mut sink,
      &mut rx_arena,
      now,
      0,
      &mut counter,
    );
    if cli.is_active() && srv.is_active() {
      break;
    }
  }
  assert!(cli.is_active() && srv.is_active());
  (cli, srv, now)
}

#[test]
fn steady_state_tx_rx_zero_alloc() -> Void {
  let (mut cli, mut srv, mut now) = setup_pair(Instant::now());
  let mut sink = RingSink::new(512);
  // Pre-size one large contiguous RX arena so zero reallocs occur during steady-state rounds.
  let mut rx_arena = BytesMut::with_capacity(8 * 1024 * 1024);
  let payload = Bytes::from(vec![0x5Au8; 32 * 1024]);
  let mut counter = 0usize;

  // Warm up TX ring, RX bitmap, stream block_of, and SACK/loss recovery tables.
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  for _ in 0..8 {
    cli.queue_send(stream, payload.clone())?;
  }
  let mut rx_bytes = 0usize;
  for _ in 0..256 {
    now += STEP;
    pump_into(
      &mut cli,
      &mut srv,
      &mut sink,
      &mut rx_arena,
      now,
      17,
      &mut counter,
    );
    pump_into(
      &mut srv,
      &mut cli,
      &mut sink,
      &mut rx_arena,
      now,
      0,
      &mut counter,
    );
    while let Some(chunk) = srv.poll_chunk() {
      rx_bytes += chunk.data.len();
    }
    if rx_bytes == 8 * 32 * 1024 && cli.stats().inflight == 0 {
      break;
    }
  }
  assert_eq!(rx_bytes, 8 * 32 * 1024);

  // Measure steady-state TX + RX + ACK + SACK loop: keep data flowing on warmed queues.
  let before = ALLOC_CNT.with(Cell::get);
  for _ in 0..8 {
    cli.queue_send(stream, payload.clone())?;
  }
  let target = rx_bytes + 8 * 32 * 1024;
  for _ in 0..256 {
    now += STEP;
    pump_into(
      &mut cli,
      &mut srv,
      &mut sink,
      &mut rx_arena,
      now,
      0,
      &mut counter,
    );
    pump_into(
      &mut srv,
      &mut cli,
      &mut sink,
      &mut rx_arena,
      now,
      0,
      &mut counter,
    );
    while let Some(chunk) = srv.poll_chunk() {
      rx_bytes += chunk.data.len();
    }
    if rx_bytes == target && cli.stats().inflight == 0 {
      break;
    }
  }
  let after = ALLOC_CNT.with(Cell::get);
  assert_eq!(rx_bytes, target);
  assert_eq!(
    after,
    before,
    "steady-state TxSink + on_datagram_bytes path allocated {} times",
    after - before
  );
  OK
}

#[test]
fn stream_reclamation_and_late_dup_drop() -> Void {
  let (mut cli, mut srv, mut now) = setup_pair(Instant::now());
  let mut sink = RingSink::new(256);
  let mut rx_arena = BytesMut::with_capacity(4 * 1024 * 1024);
  let msg = Bytes::from_static(b"stream-reclaim-payload");
  let mut counter = 0usize;
  let mut last_data_pkt: Option<Vec<u8>> = None;

  // Pump 500 short-lived ordered and unordered streams (250 each).
  for idx in 0..500u32 {
    let ordered = idx.is_multiple_of(2);
    let sid = cli.open_stream(StreamClass::Highspeed, ordered);
    cli.queue_send(sid, msg.clone())?;
    cli.finish_stream(sid)?;

    let mut fin = false;
    for _ in 0..32 {
      now += STEP;
      sink.reset();
      cli.poll_transmit_into(now, &mut sink);
      for (slot, &len) in sink.slot_li.iter().zip(&sink.used_li).take(sink.cnt) {
        let pkt = &slot[..len];
        if idx == 10 && pkt.len() > 16 && pkt[1] == PacketKind::Data.to_u8() {
          last_data_pkt = Some(pkt.to_vec());
        }
        rx_arena.extend_from_slice(pkt);
        let frozen = rx_arena.split().freeze();
        let _ = srv.on_datagram_bytes(0, frozen, now);
      }
      pump_into(
        &mut srv,
        &mut cli,
        &mut sink,
        &mut rx_arena,
        now,
        0,
        &mut counter,
      );
      while let Some(chunk) = srv.poll_chunk() {
        fin |= chunk.fin;
      }
      if fin && cli.stats().inflight == 0 {
        break;
      }
    }
    assert!(fin, "stream {idx} must deliver FIN");
  }
  // Drive one final cleanup round so both sides reclaim completed stream slots.
  now += STEP;
  pump_into(
    &mut cli,
    &mut srv,
    &mut sink,
    &mut rx_arena,
    now,
    0,
    &mut counter,
  );
  pump_into(
    &mut srv,
    &mut cli,
    &mut sink,
    &mut rx_arena,
    now,
    0,
    &mut counter,
  );
  assert_eq!(cli.stream_cnt(), 0, "client must reclaim finished streams");
  assert_eq!(srv.stream_cnt(), 0, "server must reclaim drained streams");

  // Replaying a late duplicate datagram for an already-closed remote stream must be ignored.
  let dup = last_data_pkt.expect("captured sample data packet");
  let _ = srv.on_datagram(0, &dup, now);
  assert_eq!(srv.stream_cnt(), 0);
  assert!(srv.poll_chunk().is_none());

  // Also synthesize an out-of-order FIN on an unordered stream, verify all blocks drain first.
  let u_sid = cli.open_stream(StreamClass::Highspeed, false);
  let h0 = Header::new(PacketKind::Data, srv.conv(), 50_000, 1).with_slot(0);
  let f1 = DataFrame {
    stream_id: u_sid,
    msg_seq: 1,
    frag_offset: 0,
    msg_len: 4,
    flags: FLAG_FIN | FLAG_UNORDERED_OK,
    payload: Bytes::from_static(b"tail"),
  };
  let mut buf = [0u8; 256];
  let mut w = Writer::new(&mut buf);
  h0.encode(&mut w)?;
  w.u8(PacketKind::Data.to_u8())?;
  f1.encode(&mut w)?;
  let n = w.position();
  let _ = srv.on_datagram(0, &buf[..n], now);
  assert_eq!(srv.stream_cnt(), 1, "unordered stream awaits msg_seq 0");
  let tail_chunk = srv.poll_chunk().expect("tail chunk delivered immediately");
  assert_eq!(tail_chunk.data.as_ref(), b"tail");
  assert!(tail_chunk.fin);
  assert!(srv.poll_chunk().is_none());
  // Feed msg_seq 0 now.
  let h1 = Header::new(PacketKind::Data, srv.conv(), 50_001, 2).with_slot(0);
  let f0 = DataFrame {
    stream_id: u_sid,
    msg_seq: 0,
    frag_offset: 0,
    msg_len: 4,
    flags: FLAG_UNORDERED_OK,
    payload: Bytes::from_static(b"head"),
  };
  let mut w2 = Writer::new(&mut buf);
  h1.encode(&mut w2)?;
  w2.u8(PacketKind::Data.to_u8())?;
  f0.encode(&mut w2)?;
  let n2 = w2.position();
  let _ = srv.on_datagram(0, &buf[..n2], now);
  let head_chunk = srv.poll_chunk().expect("head chunk delivered immediately");
  assert_eq!(head_chunk.data.as_ref(), b"head");
  assert!(!head_chunk.fin);
  assert!(srv.poll_chunk().is_none());
  assert_eq!(
    srv.stream_cnt(),
    0,
    "unordered stream must reclaim once earlier msg_seq and FIN both deliver"
  );
  OK
}
