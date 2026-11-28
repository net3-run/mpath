use std::{
  collections::VecDeque,
  mem, slice,
  time::{Duration, Instant},
};

use bytes::Bytes;
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use mpath_cc::CongestionMode;
use mpath_link::LinkAddr;

use crate::{
  class::StreamClass,
  config::MpConfig,
  error::{Error, Result},
  path::{AckBatch, INLINE_SKIP_LEN, LinkPath, PathState, SentBody, UNSET_NS, rel_ns},
  stream::{Chunk, Stream},
  wire::{
    AckFrame, CloseReason, DATA_HEAD_LEN, Frame, HEADER_LEN, PacketKind, PathProbe, SkipSeq,
    seq_ahead,
  },
};

mod handshake;
mod rx;
mod rx_seq;
mod stats;
mod stream;
mod tx;
mod tx_data;
mod tx_sched;

pub use tx::TxSink;

struct ScratchSink<'a, F: FnMut(usize, &[u8]) -> usize> {
  buf: &'a mut Vec<u8>,
  out: &'a mut F,
}

impl<F: FnMut(usize, &[u8]) -> usize> TxSink for ScratchSink<'_, F> {
  #[inline]
  fn acquire(&mut self, _path_id: usize, cap: usize) -> Option<&mut [u8]> {
    if self.buf.len() < cap {
      self.buf.resize(cap, 0);
    }
    Some(&mut self.buf[..cap])
  }

  #[inline]
  fn commit(&mut self, path_id: usize, len: usize) -> bool {
    (self.out)(path_id, &self.buf[..len]) != 0
  }
}

/// Reusable session-level scratch buffers eliminating hot-path stack clearing and heap allocations.
pub(crate) struct SessionScratch {
  pub ack1: AckFrame,
  pub ack2: AckFrame,
  pub batch: AckBatch,
  pub fec_recovered: Vec<(u32, Bytes)>,
  pub fec_scratch: Vec<u8>,
}

/// Control frame list that keeps the overwhelmingly common single-frame case
/// inline; only multi-frame control packets allocate.
pub(crate) enum CtlFrames {
  One(Frame),
  Many(Vec<Frame>),
}

impl CtlFrames {
  pub(crate) fn as_slice(&self) -> &[Frame] {
    match self {
      Self::One(frame) => slice::from_ref(frame),
      Self::Many(frame_li) => frame_li,
    }
  }
}

impl SessionScratch {
  fn new() -> Self {
    Self {
      ack1: AckFrame::new(0, 0),
      ack2: AckFrame::new(0, 0),
      batch: AckBatch::default(),
      fec_recovered: Vec::new(),
      fec_scratch: Vec::new(),
    }
  }
}

/// Endpoint role; determines stream-id parity and handshake order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
  Client,
  Server,
}

/// Lifecycle of one session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionState {
  Handshaking,
  Active,
  Closed(CloseReason),
}

/// Sans-I/O protocol state machine. Every clock read is a caller-supplied
/// `Instant`; every socket byte enters through [`MpSession::on_datagram`]
/// and leaves through [`MpSession::poll_transmit`].
pub struct MpSession {
  pub cfg: MpConfig,
  role: Role,
  base: Instant,
  state: SessionState,
  conv: u32,
  nonce: [u8; 16],
  peer_nonce: [u8; 16],
  peer_cap_bits: u32,
  peer_port_li: Vec<u16>,
  peer_mtu: u16,
  peer_wnd: u64,
  path_li: Vec<LinkPath>,
  /// LRU-ordered peer addresses accepted so far (bounded, refreshed on use).
  known_peer_li: Vec<LinkAddr>,
  observed_addr: Option<LinkAddr>,
  stream_of: HashMap<u32, Stream>,
  /// Dual-queue active streams partitioned by `StreamClass as usize` for O(1) HoL-free lookup.
  ready_tx_ordered: [VecDeque<u32>; 3],
  ready_tx_unordered: [VecDeque<u32>; 3],
  ready_tx_prefer_unordered: [bool; 3],
  /// Sum of `Stream::pending_byte()` per `StreamClass` in O(1).
  pending_tx_byte_by_class: [u64; 3],
  /// Sum of `Stream::tx_queued_byte` across all streams in O(1).
  total_tx_queued_byte: u64,
  /// Sum of `Stream::buffered` across all streams in O(1).
  total_rx_buffered: u64,
  /// Reassembly metadata charged against the receive window (not payload stats).
  total_rx_meta: u64,
  /// Contiguous retired peer-initiated receive stream cursor (advances by 2).
  closed_rx_una: u32,
  /// Out-of-order retired peer-initiated receive stream IDs above `closed_rx_una`.
  closed_rx_ooo: HashSet<u32>,
  /// Contiguous retired local-initiated receive stream cursor (advances by 2).
  closed_local_rx_una: u32,
  /// Out-of-order retired local-initiated receive stream IDs above `closed_local_rx_una`.
  closed_local_rx_ooo: HashSet<u32>,
  next_stream: u32,
  local_port_li: Vec<u16>,
  /// Reinject queue of `(class, body)` waiting for a healthy path.
  pub(crate) rtx_li: VecDeque<RtxJob>,
  /// Control packets queued in receive context, flushed at transmit time.
  pub(crate) pending_ctl: VecDeque<(usize, PacketKind, CtlFrames)>,
  /// Reliable `SkipSeq` retirements flushed in batched `Ack+SkipSeq` packets.
  pub(crate) pending_skip: VecDeque<SkipSeq>,
  /// Wire-seq retirements already emitted but not yet covered by a cumulative
  /// `una`. `Ack`/`Skip` packets are lossy, so an unconfirmed retirement is
  /// re-queued until the peer's `una` passes it; otherwise a single dropped
  /// `SkipSeq` leaves a permanent hole that stalls the stream and window.
  skip_pending: Vec<SkipPending>,
  /// Packed `(slot, seq)` keys mirroring `skip_pending` for O(1) dedupe.
  skip_seen: HashSet<u64>,
  /// Relative nanosecond deadline for the next retirement retry sweep.
  skip_retry_ns: u64,
  /// Unreliable low-latency application datagrams waiting to transmit (bounded; drops oldest).
  pub(crate) pending_dgram: VecDeque<Bytes>,
  /// Unreliable application datagrams delivered by the receive path.
  ready_dgram: VecDeque<Bytes>,
  /// Application chunks delivered by the receive path.
  ready: VecDeque<Chunk>,
  scratch: Vec<u8>,
  pub(crate) sc: SessionScratch,
  rate_byte: u64,
  rate_at: Instant,
  rate_bps: u64,
  last_ping: Instant,
  last_xmit: Instant,
  last_recv: Instant,
  last_smooth_tx: Instant,
  /// Round-robin cursor breaking score ties across equal paths.
  pub(crate) rr_path: usize,
  /// Transmit calls made while seeding every path with traffic.
  pub(crate) seed_xmit_cnt: u32,
  /// Bytes in flight charged against the peer-advertised window.
  pub(crate) peer_wnd_used: u64,
  pub(crate) retransmit_pkt_cnt: u64,
  wnd_announced: u64,
  close_flush: bool,
  /// True while at least one path retains handshake flight packets.
  pub(crate) handshake_flight_live: bool,
  /// Peer-port expansion already consumed by the driver.
  expanded: bool,
  /// Optional session-wide congestion mode override applied to non-reliable paths.
  cc_mode: Option<CongestionMode>,
}

/// One wire-seq retirement awaiting peer confirmation.
#[derive(Clone, Copy)]
struct SkipPending {
  skip: SkipSeq,
  tries: u8,
}

/// Packs a retirement key for the dedupe set.
#[inline]
const fn skip_key(skip: SkipSeq) -> u64 {
  (skip.slot as u64) << 32 | skip.seq as u64
}

/// One pending cross-path reinjection.
pub(crate) struct RtxJob {
  pub kind: PacketKind,
  pub class: StreamClass,
  pub body: SentBody,
  pub try_cnt: u8,
  /// Path the packet originally flew on; guaranteed to fit its size.
  pub home: usize,
  /// Original wire seq; reused on the home path so the receiver's cumulative
  /// `una` can close over the hole.
  pub orig_seq: u32,
  /// Force a fresh wire seq, used by fragments split from an oversized packet.
  pub fresh_seq: bool,
  /// Retire `(home, orig_seq)` on the receiver with a `SkipSeq`; only the first
  /// fragment of a split packet carries it.
  pub retire_orig: bool,
}

/// Receive-rate measurement window.
pub(crate) const RATE_WIN: Duration = Duration::from_millis(100);
/// WindowUpdate emitted when the advertised credit grew by one MB.
const WND_ANNOUNCE_STEP: u64 = 1024 * 1024;
/// Cap on control packets queued by the receive path.
const PENDING_CTL_CAP: usize = 64;
/// Cap on reliable wire-seq retirements awaiting batched transmission.
const PENDING_SKIP_CAP: usize = 8_192;
/// Retry cap for an unconfirmed wire-seq retirement (per RTT sweep).
const SKIP_RETRY_MAX: u8 = 12;
/// Floor for the retirement retry interval.
const SKIP_RETRY_FLOOR_NS: u64 = 10_000_000;
/// Ceiling for the retirement retry interval.
const SKIP_RETRY_CEIL_NS: u64 = 250_000_000;
/// Cap on queued outbound unreliable datagrams (drops oldest when full).
const PENDING_DGRAM_CAP: usize = 64;
/// Cap on buffered inbound unreliable datagrams.
const READY_DGRAM_CAP: usize = 256;
/// Refresh cadence of sack updates while holes stay open.
pub(crate) const SACK_REFRESH: Duration = Duration::from_millis(80);
/// Initial slow-start packets per path ACKed immediately (`every = 1`).
const ACK_IMMEDIATE_PKT: u64 = 8;
/// Cold-start receive packet threshold before ACK decimation switches from 2 to `ack_every_pkt`.
const ACK_WARMUP_PKT: u64 = 32;
const ACK_WARMUP_EVERY: u16 = 2;

impl MpSession {
  /// Fresh session with a random 16-byte handshake nonce.
  pub fn new(role: Role, cfg: MpConfig, local_port_li: Vec<u16>, now: Instant) -> Result<Self> {
    let mut nonce = [0u8; 16];
    getrandom::fill(&mut nonce)?;
    let mut conv = u32::from_be_bytes([nonce[0], nonce[1], nonce[2], nonce[3]]) | 1;
    if role == Role::Server && conv == 0 {
      conv = 1;
    }
    let next_stream = match role {
      Role::Client => 1,
      Role::Server => 2,
    };
    let init_wnd = cfg.init_wnd_clamped();
    Ok(Self {
      peer_wnd: init_wnd,
      role,
      base: now,
      state: SessionState::Handshaking,
      conv,
      nonce,
      peer_nonce: [0; 16],
      peer_cap_bits: 0,
      peer_port_li: Vec::new(),
      peer_mtu: cfg.mtu_clamped(cfg.mtu_max),
      path_li: Vec::new(),
      known_peer_li: Vec::new(),
      observed_addr: None,
      stream_of: HashMap::new(),
      ready_tx_ordered: [VecDeque::new(), VecDeque::new(), VecDeque::new()],
      ready_tx_unordered: [VecDeque::new(), VecDeque::new(), VecDeque::new()],
      ready_tx_prefer_unordered: [false; 3],
      pending_tx_byte_by_class: [0; 3],
      total_tx_queued_byte: 0,
      total_rx_buffered: 0,
      total_rx_meta: 0,
      closed_rx_una: match role {
        Role::Server => 1,
        Role::Client => 2,
      },
      closed_rx_ooo: HashSet::new(),
      closed_local_rx_una: next_stream,
      closed_local_rx_ooo: HashSet::new(),
      next_stream,
      local_port_li,
      rtx_li: VecDeque::new(),
      pending_ctl: VecDeque::new(),
      pending_skip: VecDeque::new(),
      skip_pending: Vec::new(),
      skip_seen: HashSet::new(),
      skip_retry_ns: 0,
      pending_dgram: VecDeque::new(),
      ready_dgram: VecDeque::new(),
      ready: VecDeque::new(),
      scratch: Vec::new(),
      sc: SessionScratch::new(),
      rate_byte: 0,
      rate_at: now,
      rate_bps: 0,
      last_ping: now,
      last_xmit: now,
      last_recv: now,
      last_smooth_tx: now,
      rr_path: 0,
      seed_xmit_cnt: 0,
      peer_wnd_used: 0,
      retransmit_pkt_cnt: 0,
      wnd_announced: 0,
      close_flush: false,
      handshake_flight_live: false,
      expanded: false,
      cc_mode: None,
      cfg,
    })
  }

  #[must_use]
  pub const fn role(&self) -> Role {
    self.role
  }

  #[must_use]
  pub const fn state(&self) -> SessionState {
    self.state
  }

  #[must_use]
  pub const fn conv(&self) -> u32 {
    self.conv
  }

  #[must_use]
  pub const fn is_active(&self) -> bool {
    matches!(self.state, SessionState::Active)
  }

  #[must_use]
  pub const fn is_closed(&self) -> bool {
    matches!(self.state, SessionState::Closed(_))
  }

  #[must_use]
  pub const fn peer_caps(&self) -> u32 {
    self.peer_cap_bits
  }

  #[must_use]
  pub const fn peer_mtu(&self) -> u16 {
    self.peer_mtu
  }

  #[must_use]
  #[inline]
  pub(crate) fn rel_ns(&self, now: Instant) -> u64 {
    rel_ns(self.base, now)
  }

  /// Marks expansion done, registers all peer-advertised ports on `base.ip`,
  /// and returns diagonal `(link_idx, remote)` pairs not already registered.
  #[must_use]
  pub fn plan_peer_port_expansion(
    &mut self,
    base: LinkAddr,
    link_cnt: usize,
  ) -> Vec<(usize, LinkAddr)> {
    if !self.is_active() || self.expanded || self.path_li.is_empty() || link_cnt == 0 {
      return Vec::new();
    }
    self.expanded = true;
    let port_li = mem::take(&mut self.peer_port_li);
    if port_li.is_empty() {
      return Vec::new();
    }
    for &port in &port_li {
      let mut remote = base;
      remote.port_hint = port;
      self.register_peer_addr(remote);
    }
    let avail = self.cfg.path_max.saturating_sub(self.path_li.len());
    if avail == 0 {
      return Vec::new();
    }
    let candidate_cnt = link_cnt.max(port_li.len());
    let mut out = Vec::with_capacity(avail.min(candidate_cnt));
    for (link_idx, &port) in (0..link_cnt)
      .cycle()
      .zip(port_li.iter().cycle())
      .take(candidate_cnt)
    {
      if out.len() >= avail {
        break;
      }
      let mut remote = base;
      remote.port_hint = port;
      let link_u16 = u16::try_from(link_idx).unwrap_or(u16::MAX);
      let exists = self
        .path_li
        .iter()
        .any(|p| p.link_idx == link_u16 && p.remote == remote);
      if !exists {
        out.push((link_idx, remote));
      }
    }
    out
  }

  #[must_use]
  pub const fn path_li_len(&self) -> usize {
    self.path_li.len()
  }

  #[must_use]
  pub const fn path_max(&self) -> usize {
    self.cfg.path_max
  }

  pub fn mark_expanded(&mut self) {
    self.expanded = true;
  }

  // ---- internal helpers shared by the rx/tx halves ----

  pub(crate) fn note_recv(&mut self, now: Instant) {
    self.last_recv = now;
  }

  pub(crate) fn set_peer_wnd(&mut self, wnd: u64) {
    self.peer_wnd = wnd;
  }

  pub(crate) fn set_closed(&mut self, reason: CloseReason) {
    if !self.is_closed() {
      self.state = SessionState::Closed(reason);
    }
    self.close_flush = false;
    self.pending_ctl.clear();
    for path in &mut self.path_li {
      path.rcv.ack_due = false;
      path.rcv.ack_immediate = false;
    }
  }

  /// Queues a control packet built in receive context.
  pub(crate) fn queue_ctl(&mut self, path_id: usize, kind: PacketKind, frame: Frame) {
    if self.pending_ctl.len() < PENDING_CTL_CAP {
      self
        .pending_ctl
        .push_back((path_id, kind, CtlFrames::One(frame)));
    }
  }

  /// Queues a control packet with an arbitrary frame list.
  pub(crate) fn queue_ctl_li(&mut self, path_id: usize, kind: PacketKind, frame_li: Vec<Frame>) {
    if self.pending_ctl.len() < PENDING_CTL_CAP {
      self
        .pending_ctl
        .push_back((path_id, kind, CtlFrames::Many(frame_li)));
    }
  }

  /// Queues a wire-seq retirement for reliable batched transmission.
  pub(crate) fn queue_skip(&mut self, skip: SkipSeq, now_ns: u64) {
    for path in &mut self.path_li {
      if path.slot == skip.slot {
        path.mark_lost_retired(skip.seq, now_ns);
      }
    }
    if self.pending_skip.len() < PENDING_SKIP_CAP {
      self.pending_skip.push_back(skip);
    }
  }

  /// Records a retirement that was actually emitted so it can be retried until
  /// the peer confirms it. Duplicate notes for one `(slot, seq)` collapse.
  pub(crate) fn note_skip_sent(&mut self, skip: SkipSeq) {
    let key = skip_key(skip);
    if !self.skip_seen.insert(key) {
      return;
    }
    if self.skip_pending.len() < PENDING_SKIP_CAP {
      self.skip_pending.push(SkipPending { skip, tries: 0 });
    } else {
      // Capacity refusal must not leave an untracked key behind.
      self.skip_seen.remove(&key);
    }
  }

  /// Drops retirements the peer's cumulative `una` on `slot` has now covered.
  pub(crate) fn confirm_skip(&mut self, slot: u8, una: u32) {
    if self.skip_pending.is_empty() {
      return;
    }
    let seen = &mut self.skip_seen;
    self.skip_pending.retain(|p| {
      let keep = p.skip.slot != slot || p.skip.seq >= una;
      if !keep {
        seen.remove(&skip_key(p.skip));
      }
      keep
    });
  }

  /// Re-queues unconfirmed retirements once per RTT. A lost `Ack+SkipSeq`
  /// packet must never leave a permanent hole, so retries are bounded only by
  /// the per-entry try cap and the queue capacity.
  pub(crate) fn retry_skip(&mut self, now_ns: u64) {
    if self.skip_pending.is_empty() || now_ns < self.skip_retry_ns {
      return;
    }
    let srtt_ns = self
      .path_li
      .iter()
      .map(|p| u64::try_from(p.sensor.srtt().as_nanos()).unwrap_or(u64::MAX))
      .filter(|&ns| ns > 0)
      .min()
      .unwrap_or(SKIP_RETRY_FLOOR_NS);
    self.skip_retry_ns =
      now_ns.saturating_add(srtt_ns.clamp(SKIP_RETRY_FLOOR_NS, SKIP_RETRY_CEIL_NS));
    for i in 0..self.skip_pending.len() {
      if self.pending_skip.len() >= PENDING_SKIP_CAP {
        break;
      }
      let Some(p) = self.skip_pending.get_mut(i) else {
        break;
      };
      if p.tries >= SKIP_RETRY_MAX {
        continue;
      }
      p.tries += 1;
      let skip = p.skip;
      self.pending_skip.push_back(skip);
    }
    let seen = &mut self.skip_seen;
    self.skip_pending.retain(|p| {
      let keep = p.tries < SKIP_RETRY_MAX;
      if !keep {
        seen.remove(&skip_key(p.skip));
      }
      keep
    });
  }

  #[must_use]
  pub const fn observed_addr(&self) -> Option<LinkAddr> {
    self.observed_addr
  }

  pub(crate) const fn set_observed_addr(&mut self, addr: LinkAddr) {
    self.observed_addr = Some(addr);
  }

  /// Queues a peer-observed address notification on `path_id`.
  pub fn announce_observed_addr(&mut self, path_id: usize, addr: LinkAddr) {
    self.queue_ctl(path_id, PacketKind::ObservedAddr, Frame::ObservedAddr(addr));
  }

  /// Per-path payload budget: `min(path.mtu, peer_mtu)` minus frame, SkipSeq, and optional FEC slack.
  #[must_use]
  pub(crate) fn path_payload_budget(&self, path_id: usize) -> usize {
    let fec_reserve = if self.cfg.fec_parity_cnt > 0 { 28 } else { 0 };
    self.path_li.get(path_id).map_or(0, |p| {
      usize::from(p.mtu)
        .min(usize::from(self.peer_mtu()))
        .saturating_sub(HEADER_LEN + DATA_HEAD_LEN + 1 + INLINE_SKIP_LEN + fec_reserve)
    })
  }

  /// Announces receive-window growth via a `WindowUpdate` on the first path.
  pub(crate) fn maybe_announce_wnd(&mut self) {
    let wnd = self.advertised_wnd();
    if wnd > self.wnd_announced + WND_ANNOUNCE_STEP {
      self.wnd_announced = wnd;
      self.queue_ctl(0, PacketKind::WindowUpdate, Frame::WindowUpdate(wnd));
    }
  }

  /// Refills every path's control token bucket.
  pub(crate) fn refill_ctl_all(&mut self, now_ns: u64) {
    for path in &mut self.path_li {
      path.refill_ctl(&self.cfg, now_ns);
    }
  }

  #[must_use]
  pub(crate) fn close_reason(&self) -> CloseReason {
    match self.state {
      SessionState::Closed(reason) => reason,
      _ => CloseReason::Normal,
    }
  }

  pub(crate) fn finish_close_flush(&mut self) {
    self.close_flush = false;
  }

  pub(crate) fn clear_ack_due(&mut self, path_id: usize, now_ns: u64) {
    if let Some(path) = self.path_li.get_mut(path_id) {
      path.rcv.ack_due = false;
      path.rcv.ack_from_ns = UNSET_NS;
      path.rcv.ack_eliciting_cnt = 0;
      path.rcv.ack_immediate = false;
      path.rcv.ooo_run = 0;
      path.rcv.last_ack_at_ns = now_ns.min(UNSET_NS - 1);
    }
  }

  pub(crate) fn note_ack_sent(&mut self, path_id: usize, has_holes: bool, now_ns: u64) {
    self.clear_ack_due(path_id, now_ns);
    if let Some(path) = self.path_li.get_mut(path_id) {
      if has_holes {
        path.rcv.snack_una = Some(path.rcv.bm.una());
        path.rcv.snack_hole_epoch = path.rcv.bm.hole_epoch();
      } else {
        path.rcv.snack_una = None;
        path.rcv.snack_hole_epoch = 0;
      }
    }
  }

  #[must_use]
  pub(crate) fn ack_every_thresh(&self, path: &LinkPath) -> u16 {
    let base = self.cfg.ack_every_pkt.max(1);
    if path.rcv.recv_pkt <= ACK_IMMEDIATE_PKT {
      1
    } else if path.rcv.recv_pkt < ACK_WARMUP_PKT {
      ACK_WARMUP_EVERY.min(base)
    } else if path.flight.len() > 64 || self.rate_bps >= 50_000_000 {
      base.saturating_mul(2).min(16)
    } else {
      base
    }
  }

  #[must_use]
  pub(crate) fn active_path_cnt(&self) -> usize {
    self.path_li.iter().filter(|p| p.state.is_live()).count()
  }

  #[must_use]
  pub(crate) fn has_other_live_path(&self, exclude: usize) -> bool {
    self
      .path_li
      .iter()
      .enumerate()
      .any(|(i, p)| i != exclude && p.state.is_live())
  }

  pub fn drain_path(&mut self, path_id: usize) {
    let Some(path) = self.path_li.get_mut(path_id) else {
      return;
    };
    if !path.state.is_live() {
      return;
    }
    path.state = if path.flight.is_empty() {
      PathState::Closed
    } else {
      PathState::Draining
    };
  }

  fn drain_flight_to_rtx(&mut self, path_id: usize, now_ns: u64) {
    let Some(path) = self.path_li.get_mut(path_id) else {
      return;
    };
    let slot = path.slot;
    let mut flight = mem::take(&mut path.flight);
    flight.drain_non_handshake(|seq, sent| {
      if sent.is_unreliable() {
        self.queue_skip(SkipSeq { slot, seq }, now_ns);
        return;
      }
      if sent.kind == PacketKind::Data {
        self.credit_wnd(u64::from(sent.size));
      }
      // A lost carrier must never drop reliable data. The queue is bounded by
      // the flight table that already held these packets; ACK-driven repair
      // paths still respect RTX_CAP to avoid duplicating work.
      self.rtx_li.push_back(RtxJob {
        kind: sent.kind,
        class: sent.class,
        body: sent.body,
        try_cnt: sent.reinject.saturating_add(1),
        home: path_id,
        orig_seq: seq,
        fresh_seq: false,
        retire_orig: true,
      });
    });
    if let Some(path) = self.path_li.get_mut(path_id) {
      path.flight = flight;
    }
  }

  pub(crate) fn demote_path_to_probe(&mut self, path_id: usize, now_ns: u64) {
    let Some(path) = self.path_li.get_mut(path_id) else {
      return;
    };
    if !path.state.is_live() {
      return;
    }
    path.state = PathState::Probe;
    path.activate_try_cnt = 0;
    path.activate_at_ns = now_ns.min(UNSET_NS - 1);
    path.pto_backoff = 0;
    self.drain_flight_to_rtx(path_id, now_ns);
  }

  pub fn on_path_lost(&mut self, path_id: usize, now: Instant) {
    let now_ns = self.rel_ns(now);
    let Some(path) = self.path_li.get_mut(path_id) else {
      return;
    };
    if path.state == PathState::Closed {
      return;
    }
    path.state = PathState::Closed;
    path.activate_at_ns = UNSET_NS;
    path.probe_token = 0;
    path.lane[0].on_timeout(now);
    path.lane[1].on_timeout(now);
    path.rate_est.on_timeout(now_ns);
    self.drain_flight_to_rtx(path_id, now_ns);
  }

  #[must_use]
  pub fn find_rebind_path(
    &self,
    link_idx: usize,
    src: LinkAddr,
    peer_slot: u8,
  ) -> Option<(usize, LinkAddr)> {
    let same_peer = |path: &LinkPath| {
      usize::from(path.link_idx) == link_idx
        && path.remote.kind == src.kind
        && path.remote.ip == src.ip
        && path.remote.scope_id == src.scope_id
        && path.remote.port_hint != src.port_hint
    };
    for (path_id, path) in self.path_li.iter().enumerate() {
      if same_peer(path)
        && (path.rcv.peer_slot == Some(peer_slot)
          || (self.role != Role::Server && path.rcv.peer_slot.is_none() && path.slot == peer_slot))
      {
        return Some((path_id, path.remote));
      }
    }
    if self.role != Role::Server && self.path_li.len() == 1 {
      let path = &self.path_li[0];
      if path.rcv.peer_slot.is_none() && same_peer(path) {
        return Some((0, path.remote));
      }
    }
    None
  }

  pub fn rebind_path(&mut self, path_id: usize, new_remote: LinkAddr, now: Instant) {
    let role = self.role;
    let token = getrandom::u64().unwrap_or(1) | 1;
    let Some(path) = self.path_li.get_mut(path_id) else {
      return;
    };
    if path.state == PathState::Closed {
      return;
    }
    path.remote = new_remote;
    path.rx_unverified = 0;
    path.tx_unverified = 0;
    path.validated = role == Role::Client;
    path.probe_token = token;
    if !path.reliable {
      path.state = PathState::Active;
      path.pto_backoff = 0;
    }
    let _ = now;
    self.register_peer_addr(new_remote);
    self.queue_ctl(
      path_id,
      PacketKind::PathProbe,
      Frame::PathProbe(PathProbe { token, pad_len: 0 }),
    );
    if new_remote.port_hint != 0 {
      self.announce_observed_addr(path_id, new_remote);
    }
  }

  pub fn on_ecn_ce(&mut self, path_id: usize, now: Instant) {
    let _ = now;
    let Some(path) = self.path_li.get_mut(path_id) else {
      return;
    };
    if !path.state.is_live() {
      return;
    }
    // Receive-side CE evidence is fed back in ACK_ECN; never throttle the
    // local reverse-direction window for congestion seen on the other half
    // of the connection.
    path.rcv.ce_cnt = path.rcv.ce_cnt.saturating_add(1);
    path.rcv.ack_due = true;
  }

  #[must_use]
  pub(crate) fn path_mtu_ceiling(&self, path: &LinkPath) -> u16 {
    self.cfg.mtu_ceiling(path.ipv6).min(self.peer_mtu())
  }

  pub fn on_path_emsgsize(&mut self, path_id: usize, pkt_len: usize, now: Instant) {
    let now_ns = self.rel_ns(now);
    let Some(path) = self.path_li.get_mut(path_id) else {
      return;
    };
    if path.reliable || !path.state.is_live() {
      return;
    }
    let failed = u16::try_from(pkt_len).unwrap_or(u16::MAX);
    path.note_emsgsize(failed, now_ns);
  }

  #[must_use]
  pub(crate) fn stream_queue_empty(&self, stream_id: u32) -> bool {
    self
      .stream_of
      .get(&stream_id)
      .is_some_and(|s| s.tx.is_empty() && s.frag.is_none())
  }

  pub(crate) fn note_ping(&mut self, now: Instant) {
    self.last_ping = now;
  }

  pub(crate) fn credit_wnd(&mut self, byte: u64) {
    self.peer_wnd_used = self.peer_wnd_used.saturating_sub(byte);
  }

  pub(crate) fn charge_wnd(&mut self, byte: u64) {
    self.peer_wnd_used = self.peer_wnd_used.saturating_add(byte);
  }

  pub(crate) fn smooth_starved(&self, now: Instant) -> bool {
    self.has_pending(StreamClass::Smooth)
      && now.saturating_duration_since(self.last_smooth_tx) >= self.cfg.smooth_floor
  }

  pub(crate) fn note_smooth_tx(&mut self, now: Instant) {
    self.last_smooth_tx = now;
  }

  #[must_use]
  pub const fn recv_rate_bps(&self) -> u64 {
    self.rate_bps
  }

  #[must_use]
  pub fn delivery_rate_bps(&self) -> u64 {
    self.path_li.iter().map(|p| p.sensor.bw_bps()).sum()
  }

  #[must_use]
  #[inline]
  pub const fn last_recv_at(&self) -> Instant {
    self.last_recv
  }

  #[must_use]
  pub fn max_datagram_payload(&self) -> usize {
    let min_mtu = self
      .path_li
      .iter()
      .filter(|p| p.state.is_live())
      .map(|p| usize::from(p.mtu).min(usize::from(self.peer_mtu)))
      .min()
      .unwrap_or_else(|| usize::from(self.cfg.mtu_clamped(self.cfg.mtu_base)));
    min_mtu.saturating_sub(HEADER_LEN + 3)
  }

  pub fn queue_datagram(&mut self, data: Bytes) -> Result<()> {
    if self.is_closed() {
      return Err(Error::Closed(self.close_reason()));
    }
    if u16::try_from(data.len()).is_err() {
      return Err(Error::Frame);
    }
    if self.pending_dgram.len() >= PENDING_DGRAM_CAP {
      self.pending_dgram.pop_front();
    }
    self.pending_dgram.push_back(data);
    Ok(())
  }

  pub fn poll_datagram(&mut self) -> Option<Bytes> {
    self.ready_dgram.pop_front()
  }

  pub(crate) fn push_ready_dgram(&mut self, data: Bytes) {
    if self.ready_dgram.len() >= READY_DGRAM_CAP {
      self.ready_dgram.pop_front();
    }
    self.ready_dgram.push_back(data);
  }

  pub fn update_path_remote(&mut self, path_id: usize, new_remote: LinkAddr, now: Instant) {
    self.rebind_path(path_id, new_remote, now);
  }

  pub fn on_datagram(&mut self, path_id: usize, data: &[u8], now: Instant) -> Result<usize> {
    rx::on_datagram(self, path_id, data, None, 0, now)
  }

  pub fn on_datagram_bytes(&mut self, path_id: usize, data: Bytes, now: Instant) -> Result<usize> {
    rx::on_datagram(self, path_id, &data, Some(&data), 0, now)
  }

  /// Datagram ingress carrying the received IP ECN codepoint (`0..=3`).
  pub fn on_datagram_ecn(
    &mut self,
    path_id: usize,
    data: &[u8],
    ecn: u8,
    now: Instant,
  ) -> Result<usize> {
    rx::on_datagram(self, path_id, data, None, ecn, now)
  }

  /// Owned-buffer datagram ingress carrying the received IP ECN codepoint.
  pub fn on_datagram_bytes_ecn(
    &mut self,
    path_id: usize,
    data: Bytes,
    ecn: u8,
    now: Instant,
  ) -> Result<usize> {
    rx::on_datagram(self, path_id, &data, Some(&data), ecn, now)
  }

  pub fn poll_transmit_into(&mut self, now: Instant, sink: &mut impl TxSink) -> usize {
    tx::poll_transmit(self, now, sink)
  }

  pub fn poll_transmit(
    &mut self,
    now: Instant,
    out: &mut impl FnMut(usize, &[u8]) -> usize,
  ) -> usize {
    let mut scratch = mem::take(&mut self.scratch);
    let mut sink = ScratchSink {
      buf: &mut scratch,
      out,
    };
    let n = tx::poll_transmit(self, now, &mut sink);
    self.scratch = scratch;
    n
  }

  #[must_use]
  pub fn next_timer(&self, now: Instant) -> Option<Instant> {
    tx_sched::next_timer(self, now)
  }

  pub fn set_congestion_mode(&mut self, mode: CongestionMode, now: Instant) {
    self.cc_mode = Some(mode);
    for path in &mut self.path_li {
      if path.reliable {
        continue;
      }
      path.lane[0].switch_mode(mode, now);
      path.lane[1].switch_mode(mode, now);
    }
  }

  pub fn close(&mut self, reason: CloseReason, now: Instant) {
    if self.is_closed() {
      return;
    }
    self.state = SessionState::Closed(reason);
    self.close_flush = true;
    let _ = now;
  }

  #[must_use]
  pub const fn close_pending(&self) -> bool {
    self.close_flush
  }

  #[must_use]
  pub fn has_tx_backlog(&self) -> bool {
    !self.rtx_li.is_empty()
      || !self.pending_skip.is_empty()
      || self.ready_tx_ordered.iter().any(|q| !q.is_empty())
      || self.ready_tx_unordered.iter().any(|q| !q.is_empty())
      || self.path_li.iter().any(|p| p.flight.has_data())
  }

  pub(crate) fn ts_us(&self, now: Instant) -> u32 {
    let us = now.saturating_duration_since(self.base).as_micros() as u64;
    (us & 0xFFFF_FFFF) as u32
  }
}
