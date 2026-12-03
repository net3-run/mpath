use std::time::{Duration, Instant};

use mpath_cc::{Congestion, CongestionMode, DeliveryRateEstimator, MSS_BYTE};
use mpath_link::{LinkAddr, LinkCaps, LinkKind};

use super::{
  FlightRing, LOST_RING_LEN, LostEntry, PathRecv, PathState, PmtudState, SentPacket, UNSET_NS,
};
use crate::{
  class::StreamClass,
  config::MpConfig,
  delay::PathDelaySensor,
  fec::{FecDecoder, FecEncoder},
};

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
  /// Slot retired by [`crate::MpSession::retire_path`]; inert and reusable.
  pub(crate) retired: bool,
}

impl LinkPath {
  /// Registers a path aware of underlying [`LinkCaps`] (e.g. `RELIABLE_STREAM`).
  #[must_use]
  #[expect(
    clippy::too_many_arguments,
    reason = "flat constructor arguments are intentional path setup"
  )]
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
      retired: false,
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
      .flight
      .oldest_non_handshake_entry()
      .is_some_and(|(_, s)| now_ns.saturating_sub(s.sent_ns) >= thresh_ns)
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

  #[inline]
  pub fn last_lane_activity_ns(&self) -> u64 {
    if self.rcv.last_recv_ns == UNSET_NS {
      self.lane_ka_at_ns
    } else {
      self.rcv.last_recv_ns.max(self.lane_ka_at_ns)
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
}
