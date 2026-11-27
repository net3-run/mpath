mod ack;
mod flight;
mod pmtud;
mod recv;

use std::{
  mem::size_of,
  time::{Duration, Instant},
};

pub use ack::AckMeta;
pub(crate) use ack::REORDER_PKT;
use bytes::Bytes;
pub use flight::FlightRing;
use mpath_cc::{Congestion, CongestionMode, MSS_BYTE};
use mpath_codec::Writer;
use mpath_link::{LinkAddr, LinkCaps, LinkKind};
pub use pmtud::PmtudState;
pub use recv::RecvBitmap;

use crate::{
  class::StreamClass,
  config::MpConfig,
  delay::PathDelaySensor,
  error::{Error, Result},
  wire::{DATA_HEAD_LEN, PacketKind, SkipSeq},
};

/// Wire length of one inline `SkipSeq` frame (`tag + slot + seq`).
pub(crate) const INLINE_SKIP_LEN: usize = 6;
/// Fixed ring capacity for recent lost-packet tracking (spurious loss detection).
const LOST_RING_LEN: usize = 32;
/// Max age of lost-ring entries before expiry.
const LOST_ENTRY_TTL: Duration = Duration::from_secs(5);

// Compile-time hot-path footprint guards preventing accidental struct bloat.
// In-flight packets and receiver scoreboards stay cache-line sized on 64-bit
// targets: the bounds leave only the +8 B cross-platform `Instant` and
// alignment headroom, so any new field is a deliberate size trade-off.
const _: () = {
  assert!(size_of::<SentBody>() <= 64);
  assert!(size_of::<SentPacket>() <= 104);
  assert!(size_of::<RecvBitmap>() <= 560);
  assert!(size_of::<FlightRing>() <= 112);
};

/// Bit flags packed into [`SentPacket::flags`].
const PKT_TAIL_CLONE: u8 = 1 << 0;
const PKT_HANDSHAKE: u8 = 1 << 1;
const PKT_SEQ_REUSED: u8 = 1 << 2;
const PKT_DEADLINE_CLONED: u8 = 1 << 3;
const PKT_UNRELIABLE: u8 = 1 << 4;

/// Lifecycle of one `(link, remote)` pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathState {
  /// Awaiting probe or handshake confirmation.
  Probe,
  /// Handshake or probe ack observed; primary data path.
  Active,
  /// Standby fallback path (e.g. reliable TCP), enabled when no healthy Active path fits.
  Standby,
  /// Draining remaining packets prior to permanent closure.
  Draining,
  /// Permanently closed or lost path; never resurrected.
  Closed,
}

impl PathState {
  /// True when the path can still carry session traffic (`Active` or `Standby`).
  #[must_use]
  #[inline]
  pub const fn is_live(self) -> bool {
    matches!(self, Self::Active | Self::Standby)
  }
}

/// Zero-copy representation of an in-flight packet body, avoiding per-packet heap
/// payload copies on transmission and retransmission.
#[derive(Clone, Debug)]
pub enum SentBody {
  Data {
    stream_id: u32,
    msg_seq: u32,
    frag_offset: u32,
    msg_len: u32,
    flags: u8,
    skip_slot: u8,
    skip_seq: u32,
    has_skip: bool,
    payload: Bytes,
  },
  Raw(Bytes),
}

impl SentBody {
  /// Exact serialized body length in bytes (excluding the 16-byte packet header).
  #[must_use]
  #[inline]
  pub fn wire_len(&self) -> usize {
    match self {
      Self::Data {
        payload, has_skip, ..
      } => 1 + DATA_HEAD_LEN + payload.len() + usize::from(*has_skip) * INLINE_SKIP_LEN,
      Self::Raw(bytes) => bytes.len(),
    }
  }

  /// Encodes the frame body directly into `w` in one pass.
  pub fn encode_into(&self, w: &mut Writer<'_>) -> Result<()> {
    match self {
      Self::Data {
        stream_id,
        msg_seq,
        frag_offset,
        msg_len,
        flags,
        skip_slot,
        skip_seq,
        has_skip,
        payload,
      } => {
        let len = u16::try_from(payload.len()).map_err(|_| Error::Frame)?;
        w.u8(PacketKind::Data.to_u8())?;
        w.u32_be(*stream_id)?;
        w.u32_be(*msg_seq)?;
        w.u32_be(*frag_offset)?;
        w.u32_be(*msg_len)?;
        w.u16_be(len)?;
        w.u8(*flags)?;
        w.buf(payload)?;
        if *has_skip {
          w.u8(10)?;
          SkipSeq {
            slot: *skip_slot,
            seq: *skip_seq,
          }
          .encode(w)?;
        }
        Ok(())
      }
      Self::Raw(bytes) => Ok(w.buf(bytes)?),
    }
  }

  /// Attaches an inline `SkipSeq` for zero-copy cross-path repair, returning any displaced prior skip.
  #[must_use]
  pub fn with_skip(&self, skip: SkipSeq) -> (Self, Option<SkipSeq>) {
    match self {
      Self::Data {
        stream_id,
        msg_seq,
        frag_offset,
        msg_len,
        flags,
        skip_slot,
        skip_seq,
        has_skip,
        payload,
      } => {
        let prev = (*has_skip).then_some(SkipSeq {
          slot: *skip_slot,
          seq: *skip_seq,
        });
        (
          Self::Data {
            stream_id: *stream_id,
            msg_seq: *msg_seq,
            frag_offset: *frag_offset,
            msg_len: *msg_len,
            flags: *flags,
            skip_slot: skip.slot,
            skip_seq: skip.seq,
            has_skip: true,
            payload: payload.clone(),
          },
          prev,
        )
      }
      Self::Raw(bytes) => (Self::Raw(bytes.clone()), Some(skip)),
    }
  }
}

/// Compact metadata for one in-flight wire packet.
#[derive(Clone, Debug)]
pub struct SentPacket {
  pub at: Instant,
  pub body: SentBody,
  /// Wire seq on `slot` this copy retired (cross-path repair of that original).
  pub retire_skip: Option<SkipSeq>,
  pub ts_us: u32,
  pub size: u16,
  /// Frame kind of the retained body (Data, Hello, Ping...).
  pub kind: PacketKind,
  /// Lane the bytes were budgeted against.
  pub class: StreamClass,
  pub nack_cnt: u8,
  /// Transmission count; zero means the next RTT sample is clean (Karn).
  pub reinject: u8,
  flags: u8,
}

impl SentPacket {
  #[must_use]
  pub const fn new(
    kind: PacketKind,
    class: StreamClass,
    size: u16,
    body: SentBody,
    at: Instant,
    ts_us: u32,
  ) -> Self {
    Self {
      at,
      body,
      retire_skip: None,
      ts_us,
      size,
      kind,
      class,
      nack_cnt: 0,
      reinject: 0,
      flags: 0,
    }
  }

  #[must_use]
  #[inline]
  pub const fn with_reinject(mut self, reinject: u8, seq_reused: bool) -> Self {
    self.reinject = reinject;
    if seq_reused {
      self.flags |= PKT_SEQ_REUSED;
    }
    self
  }

  #[must_use]
  #[inline]
  pub const fn with_tail_clone(mut self, retire_skip: SkipSeq) -> Self {
    self.retire_skip = Some(retire_skip);
    self.flags |= PKT_TAIL_CLONE;
    self
  }

  #[must_use]
  #[inline]
  pub const fn with_handshake(mut self) -> Self {
    self.flags |= PKT_HANDSHAKE;
    self
  }

  #[must_use]
  #[inline]
  pub const fn with_unreliable(mut self) -> Self {
    self.flags |= PKT_UNRELIABLE;
    self
  }

  #[must_use]
  #[inline]
  pub const fn is_tail_clone(&self) -> bool {
    (self.flags & PKT_TAIL_CLONE) != 0
  }

  #[must_use]
  #[inline]
  pub const fn is_handshake(&self) -> bool {
    (self.flags & PKT_HANDSHAKE) != 0
  }

  #[must_use]
  #[inline]
  pub const fn is_unreliable(&self) -> bool {
    (self.flags & PKT_UNRELIABLE) != 0
  }

  #[must_use]
  #[inline]
  pub const fn is_seq_reused(&self) -> bool {
    (self.flags & PKT_SEQ_REUSED) != 0
  }

  #[must_use]
  #[inline]
  pub const fn is_deadline_cloned(&self) -> bool {
    (self.flags & PKT_DEADLINE_CLONED) != 0
  }

  #[inline]
  pub const fn mark_deadline_cloned(&mut self) {
    self.flags |= PKT_DEADLINE_CLONED;
  }
}

/// Per-path receiver bookkeeping.
#[derive(Default)]
pub struct PathRecv {
  /// Sliding bitmap + overflow SACK/SkipSeq scoreboard.
  pub bm: RecvBitmap,
  /// Packets seen above the hole without filling it (early-NACK trigger).
  pub ooo_run: u8,
  /// Ack still owed for previously received data.
  pub ack_due: bool,
  /// Ack-eliciting datagrams received since the previous transmitted ACK.
  pub ack_eliciting_cnt: u16,
  /// Force immediate ACK emission (FIN, duplicate below una, window growth).
  pub ack_immediate: bool,
  /// When the oldest data of the pending ack arrived.
  pub ack_from: Option<Instant>,
  /// Stamp of the most recent ack sent on this path.
  pub last_ack_at: Option<Instant>,
  /// `una` of the last emitted SNACK while holes remained open.
  pub snack_una: Option<u32>,
  /// Hole epoch at the time of that last SNACK.
  pub snack_hole_epoch: u32,
  /// `ts_us` of the freshest in-order/gap-triggering packet, echoed in acks.
  pub echo_ts: u32,
  /// Sender `path_slot` observed on packets arriving on this path.
  pub peer_slot: Option<u8>,
  /// Total datagrams received on this path.
  pub recv_pkt: u64,
  /// Total accepted data payload bytes received on this path.
  pub rx_byte: u64,
  /// Counter used to keep periodic RTT-measuring clean ACKs on slow active paths.
  pub clean_ack_cnt: u32,
  pub last_recv: Option<Instant>,
}

/// Congestion lane pair and flight table of one physical path.
pub struct LinkPath {
  pub link_idx: u16,
  pub remote: LinkAddr,
  pub slot: u8,
  pub state: PathState,
  /// Usable datagram size including the fixed header, starting from the
  /// configured base or the caller's hint and probed upward by PMTUD.
  pub mtu: u16,
  pub seq: u32,
  /// Underlying link delivers ordered reliable frames (`LinkCaps::RELIABLE_STREAM`),
  /// so packet-level PTO/SNACK retransmissions and user-space CC throttling bypass it.
  pub reliable: bool,
  /// Socket could not enforce Don't Fragment, so upward MTU probes are disabled.
  pub may_fragment: bool,
  /// Remote peer / local carrier uses IPv6 (`1452` default payload ceiling vs `1472`).
  pub ipv6: bool,
  pub sensor: PathDelaySensor,
  /// `[0]` = `Highspeed` foreground lane, `[1]` = `Smooth` background lane.
  pub lane: [Congestion; 2],
  /// Control-frame token bucket level in bytes plus the refill stamp.
  pub ctl_byte: u64,
  pub ctl_at: Instant,
  /// Ring-backed in-flight packet tracker.
  pub flight: FlightRing,
  /// Cumulative acked bytes; feeds `AckSample.delivered`.
  pub delivered: u64,
  /// `(delivered, stamp)` of the previous ack, for delivery-rate deltas.
  pub ack_stamp: Option<(u64, Instant)>,
  pub rcv: PathRecv,
  /// Probe-driven path-MTU climb and blackhole fallback.
  pub pmtud: PmtudState,
  /// Last attempt timestamp for exponential-backoff `Probe -> Active` wakeups.
  pub activate_at: Option<Instant>,
  /// Count of lightweight reactivation pings issued while still in `Probe`.
  pub activate_try_cnt: u8,
  /// Consecutive PTO expirations without any intervening valid ACK.
  pub pto_backoff: u8,
  /// Peer address validation state (Client paths validated locally; Server requires
  /// non-Hello conv-matching packet or matching `PathProbeAck`).
  pub validated: bool,
  /// Total inbound bytes accounted toward the 3x anti-amplification allowance.
  pub rx_unverified: u64,
  /// Total outbound bytes emitted while `!validated`.
  pub tx_unverified: u64,
  /// Non-zero address-validation probe token (used on NAT rebinding).
  pub(crate) probe_token: u64,
  /// Bitmask of occupied slots inside `lost_ring`.
  pub(crate) lost_active: u32,
  /// Circular tracker of recently lost Data seqs `(seq, size, lane_high, marked_at, retired_at)`.
  pub(crate) lost_ring: [(u32, u16, bool, Instant, Option<Instant>); LOST_RING_LEN],
  pub(crate) lost_head: u8,
  /// Sender-side RACK reorder count and freshest confirmed transmission metadata.
  pub(crate) reordered_cnt: u8,
  /// When the RACK reorder count last grew, so a healed path re-tightens its guard.
  pub(crate) reorder_at: Option<Instant>,
  pub(crate) highest_acked_seq: Option<u32>,
  pub(crate) latest_acked_at: Option<Instant>,
}

impl LinkPath {
  /// Registers a path aware of underlying [`LinkCaps`] (e.g. `RELIABLE_STREAM`).
  #[must_use]
  pub fn new(
    link_idx: u16,
    remote: LinkAddr,
    slot: u8,
    mtu: u16,
    caps: LinkCaps,
    cfg: &MpConfig,
    now: Instant,
  ) -> Self {
    let reliable = caps.contains(LinkCaps::RELIABLE_STREAM);
    let may_fragment = caps.contains(LinkCaps::MAY_FRAGMENT);
    let ipv6 =
      caps.contains(LinkCaps::IPV6) || matches!(remote.kind, LinkKind::UdpV6 | LinkKind::TcpV6);
    let mut cc = cfg.cc;
    cc.max_cwnd = cc.max_cwnd.min(cfg.max_wnd_clamped());
    let lane = if reliable {
      let mut fixed_cc = cc;
      fixed_cc.initial_cwnd = cfg.max_wnd_clamped().max(8 * MSS_BYTE);
      fixed_cc.burst_byte_max = u32::MAX;
      fixed_cc.pacing_gain_ppm = u32::MAX;
      [
        Congestion::new(CongestionMode::Fixed, fixed_cc, now),
        Congestion::new(CongestionMode::Fixed, fixed_cc, now),
      ]
    } else {
      // The background lane keeps a generous anti-starvation floor: two stuck
      // repair packets must never wedge the whole lane at the yield minimum.
      let mut cc_smooth = cc;
      cc_smooth.min_cwnd = cc_smooth.min_cwnd.max(8 * MSS_BYTE);
      [
        Congestion::new(CongestionMode::Highspeed, cc, now),
        Congestion::new(CongestionMode::Smooth, cc_smooth, now),
      ]
    };
    Self {
      link_idx,
      remote,
      slot: slot & 0x7F,
      state: PathState::Probe,
      mtu,
      seq: 0,
      reliable,
      may_fragment,
      ipv6,
      sensor: PathDelaySensor::new(),
      lane,
      // Start with a full burst so control streams never starve at t0.
      ctl_byte: u64::from(cfg.control_burst_pkt) * u64::from(mtu),
      ctl_at: now,
      flight: FlightRing::new(),
      delivered: 0,
      ack_stamp: None,
      rcv: PathRecv::default(),
      pmtud: PmtudState::new(mtu, now),
      activate_at: None,
      activate_try_cnt: 0,
      pto_backoff: 0,
      validated: false,
      rx_unverified: 0,
      tx_unverified: 0,
      probe_token: 0,
      lost_active: 0,
      lost_ring: [(0, 0, false, now, None); LOST_RING_LEN],
      lost_head: 0,
      reordered_cnt: 0,
      reorder_at: None,
      highest_acked_seq: None,
      latest_acked_at: None,
    }
  }

  /// Exponentially backed-off PTO for `class` (`20ms..=3s << backoff.min(2)`, capped at 3s).
  #[must_use]
  #[inline]
  pub fn effective_pto(&self, class: StreamClass) -> Duration {
    let base = self
      .lane_of(class)
      .pto()
      .clamp(Duration::from_millis(20), Duration::from_secs(3));
    let shift = u32::from(self.pto_backoff.min(2));
    base
      .saturating_mul(1u32 << shift)
      .min(Duration::from_secs(3))
  }

  /// True when a non-reliable path has missed a PTO without ACK progress or holds
  /// a flight entry older than twice its backed-off PTO.
  #[must_use]
  #[inline]
  pub fn is_stale(&self, class: StreamClass, now: Instant) -> bool {
    !self.reliable
      && (self.pto_backoff > 0
        || self.oldest_entry().is_some_and(|(_, s)| {
          now.saturating_duration_since(s.at) >= self.effective_pto(class).saturating_mul(2)
        }))
  }

  #[inline]
  pub(crate) fn record_lost(&mut self, seq: u32, size: u16, lane_high: bool, now: Instant) {
    let idx = usize::from(self.lost_head) & (LOST_RING_LEN - 1);
    self.lost_ring[idx] = (seq, size, lane_high, now, None);
    self.lost_active |= 1u32 << idx;
    self.lost_head = self.lost_head.wrapping_add(1);
  }

  #[inline]
  pub(crate) fn mark_lost_retired(&mut self, seq: u32, now: Instant) {
    let mut mask = self.lost_active;
    while mask != 0 {
      let idx = mask.trailing_zeros() as usize;
      mask &= mask - 1;
      let slot = &mut self.lost_ring[idx];
      if slot.0 == seq && slot.4.is_none() {
        slot.4 = Some(now);
      }
    }
  }

  /// Congestion controller of a class (`Control` shares the high lane).
  #[must_use]
  #[inline]
  pub fn lane_of(&self, class: StreamClass) -> &Congestion {
    if class.lane_high() {
      &self.lane[0]
    } else {
      &self.lane[1]
    }
  }

  #[inline]
  pub fn lane_of_mut(&mut self, class: StreamClass) -> &mut Congestion {
    if class.lane_high() {
      &mut self.lane[0]
    } else {
      &mut self.lane[1]
    }
  }

  /// Next wire seq of this path.
  pub fn next_seq(&mut self) -> u32 {
    let seq = self.seq;
    self.seq = self.seq.wrapping_add(1);
    seq
  }

  /// Lazily refills the control token bucket from `control_bps`, advancing
  /// `ctl_at` only when whole bytes are credited (or already full) so frequent
  /// sub-ms polls never starve low budgets via integer truncation.
  pub fn refill_ctl(&mut self, cfg: &MpConfig, now: Instant) {
    let us = now.saturating_duration_since(self.ctl_at).as_micros() as u64;
    let burst = u64::from(cfg.control_burst_pkt) * u64::from(self.mtu);
    let gained = cfg.control_bps.saturating_mul(us) / 1_000_000;
    if gained > 0 || self.ctl_byte >= burst {
      self.ctl_byte = self.ctl_byte.saturating_add(gained).min(burst);
      self.ctl_at = now;
    }
  }

  /// True when the control budget affords `byte` bytes.
  #[must_use]
  pub const fn ctl_afford(&self, byte: u64) -> bool {
    self.ctl_byte >= byte
  }

  pub fn spend_ctl(&mut self, byte: u64) {
    self.ctl_byte = self.ctl_byte.saturating_sub(byte);
  }

  /// Registers an outgoing packet in the flight table.
  #[inline]
  pub fn track_sent(&mut self, seq: u32, sent: SentPacket) {
    self.flight.insert(seq, sent);
  }

  /// Earliest still-in-flight seq and packet, if any.
  #[must_use]
  #[inline]
  pub fn oldest_entry(&self) -> Option<(u32, &SentPacket)> {
    self.flight.oldest_entry()
  }

  /// Removes one acked or lost packet from the flight table.
  #[inline]
  pub fn take_sent(&mut self, seq: u32) -> Option<SentPacket> {
    self.flight.remove(seq)
  }

  /// Records one lost Data packet on PMTUD without immediately collapsing, so
  /// the caller evaluates [`Self::poll_blackhole`] after draining the full batch.
  #[inline]
  pub fn record_data_loss(&mut self, size: u16, sent_at: Instant, now: Instant) {
    self.pmtud.record_data_loss(size, sent_at, now);
  }

  /// Clock-driven blackhole check for a path that went quiet after large
  /// datagrams started dying; `true` when the path shed to the overlay floor.
  pub fn poll_blackhole(&mut self, now: Instant) -> bool {
    if !self.pmtud.poll_blackhole(now) {
      return false;
    }
    self.mtu = self.pmtud.lo();
    true
  }

  /// Feeds a kernel `EMSGSIZE` failure into PMTUD, syncing `mtu` if lowered.
  pub fn note_emsgsize(&mut self, size: u16, now: Instant) -> bool {
    let lowered = self.pmtud.on_emsgsize(size, now);
    if lowered {
      self.mtu = self.pmtud.lo();
    }
    lowered
  }

  /// RACK reorder window: grows with the observed reorder count so a genuinely
  /// reordering path is not flooded with spurious repairs, and stays bounded so
  /// a real hole is still repaired within a few RTTs.
  #[must_use]
  fn reo_wnd(&self) -> Duration {
    let min_rtt = self.sensor.min_rtt().unwrap_or(Duration::ZERO);
    let var = self.sensor.rttvar().saturating_mul(2);
    if min_rtt.is_zero() {
      return var.max(Duration::from_millis(20));
    }
    let steps = u32::from(self.reordered_cnt.clamp(1, 4));
    (min_rtt / 4 * steps)
      .max(var)
      .clamp(Duration::from_millis(5), Duration::from_millis(100))
  }

  /// RACK dual-threshold time gate: the datagram is older than the newest
  /// confirmed one by a full reorder window, or older than SRTT plus that
  /// window on the wall clock (protecting when ACK progress stalls).
  #[must_use]
  fn rack_time_ok(&self, sent: &SentPacket, now: Instant, reo_wnd: Duration) -> bool {
    let srtt = self.sensor.srtt().max(Duration::from_millis(20));
    let by_newest = self
      .latest_acked_at
      .is_some_and(|at| at.saturating_duration_since(sent.at) >= reo_wnd);
    let by_wall = now.saturating_duration_since(sent.at) >= srtt.saturating_add(reo_wnd);
    by_newest || by_wall
  }

  #[must_use]
  fn reuse_guard(&self, sent: &SentPacket, now: Instant) -> bool {
    let guard = self
      .sensor
      .srtt()
      .max(Duration::from_millis(20))
      .saturating_add((self.sensor.rttvar() * 2).max(Duration::from_millis(10)));
    now.saturating_duration_since(sent.at) >= guard
  }

  /// True when `sent` may be declared lost by sender-side gap scanning.
  ///
  /// Fresh monotonic sequence numbers trigger immediately (0.5-RTT SNACK)
  /// while no reordering has been seen. Once reordering occurs, loss needs both
  /// RACK thresholds: at least `REORDER_PKT + reordered_cnt` later packets were
  /// confirmed *and* the datagram is a reorder window older than the newest
  /// confirmation, so a merely late burst is never retransmitted. Same-path
  /// repairs reusing an older `orig_seq` wait one RTT plus jitter so stale ACKs
  /// cannot thrash.
  #[must_use]
  pub fn is_loss_eligible(&self, seq: u32, sent: &SentPacket, now: Instant) -> bool {
    if sent.is_seq_reused() {
      return self.reuse_guard(sent, now);
    }
    if self.reordered_cnt < 2 {
      return true;
    }
    let gap = self
      .highest_acked_seq
      .map_or(0, |highest| highest.wrapping_sub(seq));
    let pkt_ok = gap >= REORDER_PKT + u32::from(self.reordered_cnt);
    pkt_ok && self.rack_time_ok(sent, now, self.reo_wnd())
  }

  /// Peer-driven variant for explicit SNACK/NACK holes: the receiver already
  /// observed a gap, so only the RACK time gate guards against late reordering.
  #[must_use]
  pub fn is_nack_eligible(&self, sent: &SentPacket, now: Instant) -> bool {
    if sent.is_seq_reused() {
      return self.reuse_guard(sent, now);
    }
    self.reordered_cnt < 2 || self.rack_time_ok(sent, now, self.reo_wnd())
  }

  /// Expected delivery time (ECF + loss penalty) in microseconds for `payload_byte`.
  /// Lower is better; lossy paths pay a `1 / (1 - loss)` expected-retransmission factor.
  #[must_use]
  pub fn eta_us(&self, class: StreamClass, payload_byte: usize, now: Instant) -> u64 {
    const UNMEASURED_OWD_US: u64 = 250_000;
    let cc = self.lane_of(class);
    let decision = cc.decision(now);
    let pacing_wait_us = u64::try_from(decision.pacing_delay.as_micros()).unwrap_or(u64::MAX);
    let bw_bps = if self.reliable {
      self.sensor.bw_bps().max(1_000_000)
    } else {
      self.sensor.bw_bps().max(cc.pacing_rate()).max(64_000)
    };
    let queue_byte = decision.inflight.saturating_add(payload_byte as u64);
    let queue_tx_us = queue_byte.checked_mul(1_000_000).map_or_else(
      || (u128::from(queue_byte) * 1_000_000 / u128::from(bw_bps)) as u64,
      |num| num / bw_bps,
    );
    let srtt = self.sensor.srtt();
    let one_way_us = if srtt.is_zero() {
      UNMEASURED_OWD_US
    } else {
      u64::try_from(srtt.as_micros() / 2).unwrap_or(u64::MAX)
    };
    let loss_ppm = u64::from(cc.loss_ppm().min(850_000));
    let raw = pacing_wait_us
      .saturating_add(queue_tx_us)
      .saturating_add(one_way_us);
    let den = 1_000_000 - loss_ppm;
    raw.checked_mul(1_000_000).map_or_else(
      || u64::try_from(u128::from(raw) * 1_000_000 / u128::from(den)).unwrap_or(u64::MAX),
      |num| num / den,
    )
  }
}
