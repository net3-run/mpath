mod ack;
mod flight;
mod pmtud;
mod recv;

use std::{
  mem::size_of,
  time::{Duration, Instant},
};

pub(crate) use ack::REORDER_PKT;
pub use ack::{AckBatch, AckMeta};
use bytes::Bytes;
pub use flight::FlightRing;
use mpath_cc::{
  Congestion, CongestionMode, DeliveryRateEstimator, MSS_BYTE, PktRateState, mul_div,
};
use mpath_codec::Writer;
use mpath_link::{LinkAddr, LinkCaps, LinkKind};
pub use pmtud::PmtudState;
pub use recv::RecvBitmap;

use crate::{
  class::StreamClass,
  config::MpConfig,
  delay::PathDelaySensor,
  error::{Error, Result},
  fec::{FecDecoder, FecEncoder},
  wire::{DATA_HEAD_LEN, PacketKind, SkipSeq},
};

/// Sentinel nanosecond offset representing an unset relative timestamp.
pub const UNSET_NS: u64 = u64::MAX;
/// Wire length of one inline `SkipSeq` frame (`tag + slot + seq`).
pub(crate) const INLINE_SKIP_LEN: usize = 6;
/// Fixed ring capacity for recent lost-packet tracking (spurious loss detection).
const LOST_RING_LEN: usize = 32;
/// Max age of lost-ring entries before expiry in microseconds (5s).
const LOST_ENTRY_TTL_US: u32 = 5_000_000;
const UNSET_U32: u32 = u32::MAX;

/// Converts `now` to a bounded relative nanosecond offset from `base`.
#[must_use]
#[inline]
pub(crate) fn rel_ns(base: Instant, now: Instant) -> u64 {
  u64::try_from(now.saturating_duration_since(base).as_nanos())
    .unwrap_or(UNSET_NS - 1)
    .min(UNSET_NS - 1)
}

/// Converts a valid relative nanosecond offset back into an absolute `Instant`.
#[must_use]
#[inline]
pub(crate) fn abs_instant(base: Instant, ns: u64) -> Instant {
  base + Duration::from_nanos(ns)
}

// Compile-time hot-path footprint guards preventing accidental struct bloat.
const _: () = {
  assert!(size_of::<SentBody>() <= 64);
  assert!(size_of::<SentPacket>() <= 104);
  assert!(size_of::<RecvBitmap>() <= 560);
  assert!(size_of::<FlightRing>() <= 112);
  assert!(size_of::<PathDelaySensor>() <= 48);
  assert!(size_of::<PmtudState>() <= 88);
  // Two `CoreState` lanes carry an 8-byte EDT reciprocal each; the cap keeps
  // accidental bloat out without rejecting that pacing state.
  assert!(size_of::<LinkPath>() <= 2592);
};

/// Bit flags packed into [`SentPacket::flags`].
const PKT_TAIL_CLONE: u8 = 1 << 0;
const PKT_HANDSHAKE: u8 = 1 << 1;
const PKT_SEQ_REUSED: u8 = 1 << 2;
const PKT_DEADLINE_CLONED: u8 = 1 << 3;
const PKT_UNRELIABLE: u8 = 1 << 4;
const PKT_APP_LIMITED: u8 = 1 << 5;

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

  /// Stable numeric code used by status snapshots and logs.
  #[must_use]
  pub const fn code(self) -> u8 {
    match self {
      Self::Probe => 0,
      Self::Active => 1,
      Self::Standby => 2,
      Self::Draining => 3,
      Self::Closed => 4,
    }
  }

  /// Inverse of [`PathState::code`].
  #[must_use]
  pub const fn from_code(code: u8) -> Option<Self> {
    match code {
      0 => Some(Self::Probe),
      1 => Some(Self::Active),
      2 => Some(Self::Standby),
      3 => Some(Self::Draining),
      4 => Some(Self::Closed),
      _ => None,
    }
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
  /// Exact serialized body length in bytes (excluding the 11-byte packet header).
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

/// Compact metadata for one in-flight wire packet (<= 104 B).
#[derive(Clone, Debug)]
pub struct SentPacket {
  pub sent_ns: u64,
  pub rate_delivered: u64,
  pub body: SentBody,
  pub rate_first_sent_delta_us: u32,
  pub rate_delivered_delta_us: u32,
  retire_seq: u32,
  pub size: u16,
  retire_slot: u8,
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
    sent_ns: u64,
  ) -> Self {
    Self {
      sent_ns,
      rate_delivered: 0,
      body,
      rate_first_sent_delta_us: 0,
      rate_delivered_delta_us: 0,
      retire_seq: 0,
      size,
      retire_slot: u8::MAX,
      kind,
      class,
      nack_cnt: 0,
      reinject: 0,
      flags: 0,
    }
  }

  /// Original wire seq on `slot` this copy retired, if any.
  #[must_use]
  #[inline]
  pub const fn retire_skip(&self) -> Option<SkipSeq> {
    if self.retire_slot == u8::MAX {
      None
    } else {
      Some(SkipSeq {
        slot: self.retire_slot,
        seq: self.retire_seq,
      })
    }
  }

  /// Attaches delivery-rate estimator baseline captured at send time.
  #[must_use]
  #[inline]
  pub const fn with_rate(mut self, st: PktRateState) -> Self {
    self.rate_delivered = st.delivered;
    self.rate_first_sent_delta_us = st.first_sent_delta_us;
    self.rate_delivered_delta_us = st.delivered_delta_us;
    if st.app_limited {
      self.flags |= PKT_APP_LIMITED;
    } else {
      self.flags &= !PKT_APP_LIMITED;
    }
    self
  }

  /// Reconstructs the delivery-rate snapshot carried by this packet.
  #[must_use]
  #[inline]
  pub const fn rate_state(&self) -> PktRateState {
    PktRateState {
      delivered: self.rate_delivered,
      first_sent_delta_us: self.rate_first_sent_delta_us,
      delivered_delta_us: self.rate_delivered_delta_us,
      app_limited: (self.flags & PKT_APP_LIMITED) != 0,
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
    self.retire_slot = retire_skip.slot;
    self.retire_seq = retire_skip.seq;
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

/// Compact 16-byte lost-packet record (spurious loss detection).
#[derive(Clone, Copy)]
pub(crate) struct LostEntry {
  pub seq: u32,
  pub marked_us: u32,
  pub retired_delta_us: u32,
  pub size: u16,
  pub lane_high: bool,
}

impl LostEntry {
  const EMPTY: Self = Self {
    seq: 0,
    marked_us: 0,
    retired_delta_us: UNSET_U32,
    size: 0,
    lane_high: false,
  };
}

/// Per-path receiver bookkeeping.
pub struct PathRecv {
  /// Sliding bitmap + overflow SACK/SkipSeq scoreboard.
  pub bm: RecvBitmap,
  /// When the oldest data of the pending ack arrived (ns relative to base).
  pub ack_from_ns: u64,
  /// Stamp of the most recent ack sent on this path (ns relative to base).
  pub last_ack_at_ns: u64,
  pub last_recv_ns: u64,
  /// Total datagrams received on this path.
  pub recv_pkt: u64,
  /// Total accepted data payload bytes received on this path.
  pub rx_byte: u64,
  /// Datagrams received with ECT(0) on this path.
  pub ect0_cnt: u64,
  /// Datagrams received with ECT(1) on this path.
  pub ect1_cnt: u64,
  /// Datagrams received with CE on this path.
  pub ce_cnt: u64,
  /// Cumulative data packets whose hole was repaired by FEC on this path.
  pub fec_recovered_cnt: u64,
  /// Counter used to keep periodic RTT-measuring clean ACKs on slow active paths.
  pub clean_ack_cnt: u32,
  /// Hole epoch at the time of that last SNACK.
  pub snack_hole_epoch: u32,
  /// `una` of the last emitted SNACK while holes remained open.
  pub snack_una: Option<u32>,
  /// Ack-eliciting datagrams received since the previous transmitted ACK.
  pub ack_eliciting_cnt: u16,
  /// Packets seen above the hole without filling it (early-NACK trigger).
  pub ooo_run: u8,
  /// Ack still owed for previously received data.
  pub ack_due: bool,
  /// Force immediate ACK emission (FIN, duplicate below una, window growth).
  pub ack_immediate: bool,
  /// Sender `path_slot` observed on packets arriving on this path.
  pub peer_slot: Option<u8>,
}

impl Default for PathRecv {
  fn default() -> Self {
    Self {
      bm: RecvBitmap::default(),
      ack_from_ns: UNSET_NS,
      last_ack_at_ns: UNSET_NS,
      last_recv_ns: UNSET_NS,
      recv_pkt: 0,
      rx_byte: 0,
      ect0_cnt: 0,
      ect1_cnt: 0,
      ce_cnt: 0,
      fec_recovered_cnt: 0,
      clean_ack_cnt: 0,
      snack_hole_epoch: 0,
      snack_una: None,
      ack_eliciting_cnt: 0,
      ooo_run: 0,
      ack_due: false,
      ack_immediate: false,
      peer_slot: None,
    }
  }
}

/// Congestion lane pair, delivery-rate estimator, and flight table of one physical path.
pub struct LinkPath {
  pub remote: LinkAddr,
  pub sensor: PathDelaySensor,
  /// `[0]` = `Highspeed` foreground lane, `[1]` = `Smooth` background lane.
  pub lane: [Congestion; 2],
  pub(crate) rate_est: DeliveryRateEstimator,
  /// Control-frame token bucket level in bytes plus relative refill stamp.
  pub ctl_byte: u64,
  pub ctl_at_ns: u64,
  /// Ring-backed in-flight packet tracker.
  pub flight: FlightRing,
  /// Cumulative acked bytes; feeds `AckSample.delivered`.
  pub delivered: u64,
  /// Highest CE counter observed in peer ACK_ECN feedback.
  pub peer_ce_cnt: u64,
  pub ack_stamp_byte: u64,
  pub ack_stamp_ns: u64,
  pub rcv: PathRecv,
  /// Probe-driven path-MTU climb and blackhole fallback.
  pub pmtud: PmtudState,
  /// Last attempt timestamp for exponential-backoff `Probe -> Active` wakeups.
  pub activate_at_ns: u64,
  /// When the RACK reorder count last grew, so a healed path re-tightens its guard.
  pub(crate) reorder_at_ns: u64,
  pub(crate) latest_acked_at_ns: u64,
  /// Total inbound bytes accounted toward the 3x anti-amplification allowance.
  pub rx_unverified: u64,
  /// Total outbound bytes emitted while `!validated`.
  pub tx_unverified: u64,
  /// Non-zero address-validation probe token (used on NAT rebinding).
  pub(crate) probe_token: u64,
  pub(crate) fec_enc: Option<Box<FecEncoder>>,
  pub(crate) fec_dec: Option<Box<FecDecoder>>,
  /// Lazily allocated tracker of recently lost Data seqs (32 × 16 B = 512 B on heap).
  pub(crate) lost_ring: Option<Box<[LostEntry; LOST_RING_LEN]>>,
  /// Bitmask of occupied slots inside `lost_ring`.
  pub(crate) lost_active: u32,
  pub seq: u32,
  pub(crate) highest_acked_seq: u32,
  pub link_idx: u16,
  /// Usable datagram size including the fixed header.
  pub mtu: u16,
  pub slot: u8,
  pub state: PathState,
  pub reliable: bool,
  pub may_fragment: bool,
  pub ipv6: bool,
  pub activate_try_cnt: u8,
  pub pto_backoff: u8,
  /// Last per-lane keepalive emission, used to keep this LANE's NAT binding warm.
  pub(crate) lane_ka_at_ns: u64,
  pub validated: bool,
  pub(crate) lost_head: u8,
  pub(crate) reordered_cnt: u8,
  pub(crate) has_highest_acked: bool,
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
    clock: (Instant, u64),
  ) -> Self {
    let (now, now_ns) = clock;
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
      let mut cc_smooth = cc;
      cc_smooth.min_cwnd = cc_smooth.min_cwnd.max(8 * MSS_BYTE);
      [
        Congestion::new(CongestionMode::Highspeed, cc, now),
        Congestion::new(CongestionMode::Smooth, cc_smooth, now),
      ]
    };
    let fec_enc = (!reliable && cfg.fec_parity_cnt > 0)
      .then(|| Box::new(FecEncoder::new(cfg.fec_group_len, cfg.fec_parity_cnt)));
    let stamp = now_ns.min(UNSET_NS - 1);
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
      rate_est: DeliveryRateEstimator::new(),
      ctl_byte: u64::from(cfg.control_burst_pkt) * u64::from(mtu),
      ctl_at_ns: stamp,
      flight: FlightRing::new(),
      delivered: 0,
      peer_ce_cnt: 0,
      ack_stamp_byte: 0,
      ack_stamp_ns: UNSET_NS,
      rcv: PathRecv::default(),
      pmtud: PmtudState::new(mtu, stamp),
      activate_at_ns: UNSET_NS,
      activate_try_cnt: 0,
      pto_backoff: 0,
      lane_ka_at_ns: stamp,
      validated: false,
      rx_unverified: 0,
      tx_unverified: 0,
      probe_token: 0,
      fec_enc,
      fec_dec: None,
      lost_active: 0,
      lost_ring: None,
      lost_head: 0,
      reordered_cnt: 0,
      reorder_at_ns: UNSET_NS,
      highest_acked_seq: 0,
      has_highest_acked: false,
      latest_acked_at_ns: UNSET_NS,
    }
  }

  #[inline]
  pub(crate) fn ensure_fec_dec(&mut self) -> &mut FecDecoder {
    self
      .fec_dec
      .get_or_insert_with(|| Box::new(FecDecoder::new()))
  }

  /// Exponentially backed-off PTO for `class` (`20ms..=3s << backoff.min(2)`, capped at 3s).
  /// Bulk flights (`flight.len() > 4`) add `2 * srtt` headroom so SACK-truncated bulk flights
  /// have at least two RTTs for hole repair before destructive RTO fires.
  #[must_use]
  #[inline]
  pub fn effective_pto(&self, class: StreamClass) -> Duration {
    let mut base = self.lane_of(class).pto();
    if self.flight.len() > 4 {
      base = base.saturating_add(self.sensor.srtt().saturating_mul(2));
    }
    let clamped = base.clamp(Duration::from_millis(20), Duration::from_secs(3));
    let shift = u32::from(self.pto_backoff.min(2));
    clamped
      .saturating_mul(1u32 << shift)
      .min(Duration::from_secs(3))
  }

  /// True when a non-reliable path has missed a PTO without ACK progress or holds
  /// a flight entry older than twice its backed-off PTO.
  #[must_use]
  #[inline]
  pub fn is_stale(&self, class: StreamClass, now_ns: u64) -> bool {
    if self.reliable {
      return false;
    }
    if self.pto_backoff > 0 {
      return true;
    }
    let thresh_ns =
      u64::try_from(self.effective_pto(class).saturating_mul(2).as_nanos()).unwrap_or(u64::MAX);
    self
      .oldest_entry()
      .is_some_and(|(_, s)| now_ns.saturating_sub(s.sent_ns) >= thresh_ns)
  }

  #[inline]
  pub(crate) fn record_lost(&mut self, seq: u32, size: u16, lane_high: bool, now_ns: u64) {
    let idx = usize::from(self.lost_head) & (LOST_RING_LEN - 1);
    let ring = self
      .lost_ring
      .get_or_insert_with(|| Box::new([LostEntry::EMPTY; LOST_RING_LEN]));
    ring[idx] = LostEntry {
      seq,
      marked_us: (now_ns / 1_000) as u32,
      retired_delta_us: UNSET_U32,
      size,
      lane_high,
    };
    self.lost_active |= 1u32 << idx;
    self.lost_head = self.lost_head.wrapping_add(1);
  }

  #[inline]
  pub(crate) fn mark_lost_retired(&mut self, seq: u32, now_ns: u64) {
    let Some(ring) = self.lost_ring.as_mut() else {
      return;
    };
    let now_us = (now_ns / 1_000) as u32;
    let mut mask = self.lost_active;
    while mask != 0 {
      let idx = mask.trailing_zeros() as usize;
      mask &= mask - 1;
      let slot = &mut ring[idx];
      if slot.seq == seq && slot.retired_delta_us == UNSET_U32 {
        slot.retired_delta_us = now_us.wrapping_sub(slot.marked_us);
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
  /// `ctl_at_ns` only when whole bytes are credited (or already full).
  pub fn refill_ctl(&mut self, cfg: &MpConfig, now_ns: u64) {
    let us = now_ns.saturating_sub(self.ctl_at_ns) / 1_000;
    let burst = u64::from(cfg.control_burst_pkt) * u64::from(self.mtu);
    let gained = cfg.control_bps.saturating_mul(us) / 1_000_000;
    if gained > 0 || self.ctl_byte >= burst {
      self.ctl_byte = self.ctl_byte.saturating_add(gained).min(burst);
      self.ctl_at_ns = now_ns.min(UNSET_NS - 1);
    }
  }

  #[must_use]
  pub const fn ctl_afford(&self, byte: u64) -> bool {
    self.ctl_byte >= byte
  }

  pub fn spend_ctl(&mut self, byte: u64) {
    self.ctl_byte = self.ctl_byte.saturating_sub(byte);
  }

  /// Captures delivery-rate state and inserts an outgoing packet in the flight table.
  #[inline]
  pub fn track_sent_at(&mut self, seq: u32, mut sent: SentPacket, app_limited: bool) {
    if !self.reliable {
      if app_limited {
        self.rate_est.set_app_limited(true);
      }
      let inflight_zero = self.flight.is_empty();
      let rate_st = self
        .rate_est
        .on_packet_sent(seq, sent.sent_ns, inflight_zero);
      sent = sent.with_rate(rate_st);
    }
    self.flight.insert(seq, sent);
  }

  /// Registers an outgoing packet directly in the flight table.
  #[inline]
  pub fn track_sent(&mut self, seq: u32, sent: SentPacket) {
    self.flight.insert(seq, sent);
  }

  #[must_use]
  #[inline]
  pub fn oldest_entry(&self) -> Option<(u32, &SentPacket)> {
    self.flight.oldest_entry()
  }

  #[inline]
  pub fn take_sent(&mut self, seq: u32) -> Option<SentPacket> {
    self.flight.remove(seq)
  }

  #[inline]
  pub fn record_data_loss(&mut self, size: u16, sent_ns: u64, now_ns: u64) {
    self.pmtud.record_data_loss(size, sent_ns, now_ns);
  }

  pub fn poll_blackhole(&mut self, now_ns: u64) -> bool {
    if !self.pmtud.poll_blackhole(now_ns) {
      return false;
    }
    self.mtu = self.pmtud.lo();
    true
  }

  pub fn note_emsgsize(&mut self, size: u16, now_ns: u64) -> bool {
    let lowered = self.pmtud.on_emsgsize(size, now_ns);
    if lowered {
      self.mtu = self.pmtud.lo();
    }
    lowered
  }

  #[must_use]
  fn reo_wnd_ns(&self) -> u64 {
    let min_us = u64::from(self.sensor.min_rtt_us());
    let var_ns = u64::from(self.sensor.rttvar_us()) * 2_000;
    if min_us == 0 {
      return var_ns.max(20_000_000);
    }
    let steps = u64::from(self.reordered_cnt.clamp(1, 4));
    ((min_us * 1_000 / 4) * steps)
      .max(var_ns)
      .clamp(5_000_000, 100_000_000)
  }

  #[must_use]
  fn rack_time_ok(&self, sent: &SentPacket, now_ns: u64, reo_wnd_ns: u64) -> bool {
    let srtt_ns = (u64::from(self.sensor.srtt_us()) * 1_000).max(20_000_000);
    let by_newest = self.latest_acked_at_ns != UNSET_NS
      && self.latest_acked_at_ns.saturating_sub(sent.sent_ns) >= reo_wnd_ns;
    let by_wall = now_ns.saturating_sub(sent.sent_ns) >= srtt_ns.saturating_add(reo_wnd_ns);
    by_newest || by_wall
  }

  #[must_use]
  fn reuse_guard(&self, sent: &SentPacket, now_ns: u64) -> bool {
    // A reused wire seq retransmits a known hole on its home path. Judge it by
    // the path's propagation RTT, not the queue-inflated `srtt`: under drops
    // the smoothed RTT bloats, and gating re-detection on it stranded holes for
    // hundreds of milliseconds or longer.
    let base_us = self.sensor.min_rtt_us().max(1_000);
    let rtt_ns = (u64::from(base_us) * 1_000).max(20_000_000);
    let var_ns = (u64::from(self.sensor.rttvar_us()) * 2_000).clamp(5_000_000, 10_000_000);
    now_ns.saturating_sub(sent.sent_ns) >= rtt_ns.saturating_add(var_ns)
  }

  #[must_use]
  pub fn is_loss_eligible(&self, seq: u32, sent: &SentPacket, now_ns: u64) -> bool {
    if sent.is_seq_reused() {
      return self.reuse_guard(sent, now_ns);
    }
    if self.reordered_cnt < 2 {
      return true;
    }
    let gap = if self.has_highest_acked {
      self.highest_acked_seq.wrapping_sub(seq)
    } else {
      0
    };
    let pkt_ok = gap >= REORDER_PKT + u32::from(self.reordered_cnt);
    pkt_ok && self.rack_time_ok(sent, now_ns, self.reo_wnd_ns())
  }

  #[must_use]
  pub fn is_nack_eligible(&self, sent: &SentPacket, now_ns: u64) -> bool {
    if sent.is_seq_reused() {
      return self.reuse_guard(sent, now_ns);
    }
    self.reordered_cnt < 2 || self.rack_time_ok(sent, now_ns, self.reo_wnd_ns())
  }

  /// Expected delivery time (ECF + loss penalty) in microseconds for `payload_byte`.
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
    let queue_tx_us = mul_div(queue_byte, 1_000_000, bw_bps);
    let srtt_us = u64::from(self.sensor.srtt_us());
    let one_way_us = if srtt_us == 0 {
      UNMEASURED_OWD_US
    } else {
      srtt_us / 2
    };
    let loss_ppm = u64::from(cc.loss_ppm().min(850_000));
    let raw = pacing_wait_us
      .saturating_add(queue_tx_us)
      .saturating_add(one_way_us);
    let den = 1_000_000 - loss_ppm;
    raw
      .checked_mul(1_000_000)
      .map_or_else(|| mul_div(raw, 1_000_000, den), |num| num / den)
  }
}
