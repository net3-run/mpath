use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use ihash::{HashMap, HashMapExt, HashSet, HashSetExt};
use mpath_cc::CongestionMode;
use mpath_link::LinkAddr;

use crate::{
  class::StreamClass,
  config::MpConfig,
  error::Result,
  path::{AckBatch, LinkPath, SentBody, rel_ns},
  stream::{Chunk, Stream},
  wire::{AckFrame, CloseReason, Frame, Inbound, PacketKind, SkipSeq, seq_ahead},
};

mod access;
mod dgram;
mod entry;
mod handshake;
mod path_evict;
mod path_ops;
mod queue;
mod rx;
mod rx_seq;
mod stats;
mod stream;
mod tx;
mod tx_data;
mod tx_sched;

pub use path_evict::RetiredPath;
pub use stats::FlightDebug;
pub use tx::TxSink;

/// Reusable session-level scratch buffers eliminating hot-path stack clearing and heap allocations.
pub(crate) struct SessionScratch {
  pub ack1: AckFrame,
  pub ack2: AckFrame,
  pub batch: AckBatch,
  pub fec_recovered: Vec<(u32, Bytes)>,
  pub fec_scratch: Vec<u8>,
  pub ctl_frame_li: Vec<Inbound>,
}

impl SessionScratch {
  fn new() -> Self {
    Self {
      ack1: AckFrame::new(0, 0),
      ack2: AckFrame::new(0, 0),
      batch: AckBatch::default(),
      fec_recovered: Vec::new(),
      fec_scratch: Vec::new(),
      ctl_frame_li: Vec::new(),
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
  pub(crate) cfg: MpConfig,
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
  /// Next wire slot id offered to a new path; retired slots stay reserved
  /// until this counter wraps so stale `SkipSeq`s can never alias a live path.
  next_slot: u8,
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
  pub(crate) pending_ctl: VecDeque<(usize, PacketKind, Frame)>,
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
  /// Wire slot of `home` at capture time. The slot outlives the path: a
  /// retired path's index hosts a fresh identity, so retire feedback must
  /// always target the captured slot rather than the current one.
  pub home_slot: u8,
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
/// Silence after which an idle live path becomes evictable.
pub(crate) const PATH_IDLE_EVICT_NS: u64 = 5_000_000_000;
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
      next_slot: 0,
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

  /// Capability bits advertised by the peer during the handshake.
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

  #[must_use]
  pub const fn path_li_len(&self) -> usize {
    self.path_li.len()
  }

  /// Paths the table can still hold: appends that fit plus retired slots that
  /// [`MpSession::add_path_at`] can take over.
  #[must_use]
  pub fn free_path_slot_cnt(&self) -> usize {
    self
      .path_max()
      .saturating_sub(self.path_li.iter().filter(|p| !p.retired).count())
  }

  #[must_use]
  pub const fn path_max(&self) -> usize {
    self.cfg.path_max
  }

  pub fn mark_expanded(&mut self) {
    self.expanded = true;
  }
}
