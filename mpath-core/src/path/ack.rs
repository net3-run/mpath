use std::time::{Duration, Instant};

use mpath_cc::{AckSample, LossSample, RateSample};

use super::{LOST_ENTRY_TTL_US, LinkPath, PathState, SentPacket, UNSET_NS, UNSET_U32};
use crate::{
  class::StreamClass,
  config::MTU_MIN,
  wire::{PacketKind, SACK_MAX, SackRange, SkipSeq, seq_ahead},
};

/// Cap on sender-side locally detected holes per ack batch.
pub(crate) const LOST_MAX: usize = 256;
/// Reordering threshold (in packets) before SACK holes declare loss.
pub(crate) const REORDER_PKT: u32 = 3;
/// Quiet span after which one observed reorder event is forgotten (2s in ns).
const REORDER_MEMORY_NS: u64 = 2_000_000_000;

/// Per-lane confirmation totals of one ack batch, reused across calls in `SessionScratch`.
pub struct AckBatch {
  pub cnt: usize,
  pub high_byte: u32,
  pub smooth_byte: u32,
  pub high_seq: Option<u32>,
  pub smooth_seq: Option<u32>,
  /// Relative send timestamp (ns) of the newest RTT-eligible clean packet (`UNSET_NS` = None).
  pub high_sent_ns: u64,
  pub smooth_sent_ns: u64,
  /// Peer-window bytes freed by confirmed or loss-taken data packets.
  pub wnd_credit: u64,
  /// Largest confirmed data datagram size, feeding PMTUD blackhole recovery.
  pub max_size: u16,
  /// Newest send timestamp (ns) of an acknowledged small (`<= MTU_MIN`) data datagram.
  pub small_sent_ns: u64,
  pub rate_sample: RateSample,
  /// Packets the ack proves lost: holes below the highest sacked seq.
  pub lost: Vec<(u32, SentPacket)>,
  /// Original seqs to retire on the receiver (cross-path repairs acked).
  pub retired: Vec<SkipSeq>,
}

impl Default for AckBatch {
  fn default() -> Self {
    Self {
      cnt: 0,
      high_byte: 0,
      smooth_byte: 0,
      high_seq: None,
      smooth_seq: None,
      high_sent_ns: UNSET_NS,
      smooth_sent_ns: UNSET_NS,
      wnd_credit: 0,
      max_size: 0,
      small_sent_ns: UNSET_NS,
      rate_sample: RateSample::default(),
      lost: Vec::new(),
      retired: Vec::new(),
    }
  }
}

/// Per-lane metadata passed when feeding an ack or RTT sample into `LinkPath`.
#[derive(Clone, Copy)]
pub struct AckMeta {
  pub class: StreamClass,
  pub byte: u32,
  pub highest: u32,
  pub ack_delay: Duration,
  pub app_limited: bool,
  pub rate: Option<RateSample>,
  pub now: Instant,
  pub now_ns: u64,
}

impl AckBatch {
  /// Clears scalar counters and drains `lost`/`retired` in place while retaining heap capacity.
  #[inline]
  pub fn reset(&mut self) {
    self.cnt = 0;
    self.high_byte = 0;
    self.smooth_byte = 0;
    self.high_seq = None;
    self.smooth_seq = None;
    self.high_sent_ns = UNSET_NS;
    self.smooth_sent_ns = UNSET_NS;
    self.wnd_credit = 0;
    self.max_size = 0;
    self.small_sent_ns = UNSET_NS;
    self.rate_sample = RateSample::default();
    self.lost.clear();
    self.retired.clear();
  }

  fn feed(&mut self, sent: &SentPacket, seq: u32, rtt_eligible: bool) {
    self.cnt += 1;
    if sent.kind == PacketKind::Data {
      self.wnd_credit += u64::from(sent.size);
      self.max_size = self.max_size.max(sent.size);
      if sent.size <= MTU_MIN
        && (self.small_sent_ns == UNSET_NS || sent.sent_ns > self.small_sent_ns)
      {
        self.small_sent_ns = sent.sent_ns;
      }
    }
    if let Some(skip) = sent.retire_skip() {
      self.retired.push(skip);
    }
    if sent.class.lane_high() {
      self.high_byte += u32::from(sent.size);
      if self.high_seq.is_none_or(|h| seq_ahead(seq, h)) {
        self.high_seq = Some(seq);
      }
      if rtt_eligible
        && sent.reinject == 0
        && (self.high_sent_ns == UNSET_NS || sent.sent_ns > self.high_sent_ns)
      {
        self.high_sent_ns = sent.sent_ns;
      }
    } else {
      self.smooth_byte += u32::from(sent.size);
      if self.smooth_seq.is_none_or(|h| seq_ahead(seq, h)) {
        self.smooth_seq = Some(seq);
      }
      if rtt_eligible
        && sent.reinject == 0
        && (self.smooth_sent_ns == UNSET_NS || sent.sent_ns > self.smooth_sent_ns)
      {
        self.smooth_sent_ns = sent.sent_ns;
      }
    }
  }
}

impl LinkPath {
  /// Applies one ack frame into a caller-supplied `AckBatch` scratch buffer;
  /// returns `true` when at least one in-flight packet was newly confirmed.
  #[expect(
    clippy::too_many_arguments,
    reason = "flat ack hot path keeps scratch state explicit"
  )]
  pub fn apply_ack_into(
    &mut self,
    una: u32,
    sack_li: &[SackRange],
    rtx_avail: usize,
    same_path: bool,
    clock: (Instant, u64),
    batch: &mut AckBatch,
  ) -> bool {
    let (now, now_ns) = clock;
    batch.reset();
    let stamp_ns = now_ns.min(UNSET_NS - 1);
    let mut reordered_cnt = self.reordered_cnt;
    let mut reorder_at_ns = self.reorder_at_ns;
    let mut highest_acked = self.highest_acked_seq;
    let mut has_highest_acked = self.has_highest_acked;
    let mut latest_at_ns = self.latest_acked_at_ns;
    let prev_highest = self.has_highest_acked.then_some(self.highest_acked_seq);
    let reliable = self.reliable;

    macro_rules! record_ack {
      ($seq:expr, $sent:expr) => {{
        let rtt_eligible = prev_highest.is_none_or(|prev| seq_ahead($seq, prev));
        if !reliable && $sent.kind != PacketKind::Hello && $sent.kind != PacketKind::HelloAck {
          self.rate_est.on_packet_acked(
            $seq,
            u64::from($sent.size),
            $sent.sent_ns,
            $sent.rate_state(),
            stamp_ns,
            &mut batch.rate_sample,
          );
        }
        if same_path
          && $sent.kind == PacketKind::Data
          && $sent.class != StreamClass::Control
          && !$sent.is_seq_reused()
          && !$sent.is_tail_clone()
        {
          if has_highest_acked {
            if seq_ahead(highest_acked, $seq) {
              reordered_cnt = reordered_cnt.saturating_add(1);
              reorder_at_ns = stamp_ns;
            } else {
              highest_acked = $seq;
            }
          } else {
            highest_acked = $seq;
            has_highest_acked = true;
          }
          if latest_at_ns == UNSET_NS || $sent.sent_ns > latest_at_ns {
            latest_at_ns = $sent.sent_ns;
          }
        }
        batch.feed($sent, $seq, rtt_eligible);
      }};
    }

    self.flight.drain_below(una, |seq, sent| {
      record_ack!(seq, sent);
    });
    if !self.flight.is_empty() {
      // Walk each covered wire seq at most once. Valid SACK ranges are sorted
      // and disjoint; clamping to the previous end also neutralizes a hostile
      // ACK that repeats one range 250 times across the whole window.
      let mut covered_end = una;
      for range in sack_li {
        let Some((head, tail)) = self.flight.ring_span() else {
          break;
        };
        let len = u32::from(range.len);
        if len == 0 {
          continue;
        }
        let r_end = range.start.wrapping_add(len);
        if !seq_ahead(r_end, head) || !seq_ahead(tail, range.start) {
          continue;
        }
        let start = if seq_ahead(range.start, head) {
          range.start
        } else {
          head
        };
        let start = if seq_ahead(start, covered_end) {
          start
        } else {
          covered_end
        };
        let end = if seq_ahead(tail, r_end) { r_end } else { tail };
        if !seq_ahead(end, start) {
          continue;
        }
        let clamped_len = end.wrapping_sub(start);
        for off in 0..clamped_len {
          let seq = start.wrapping_add(off);
          if let Some(sent) = self.flight.remove_ring(seq) {
            record_ack!(seq, &sent);
          }
        }
        covered_end = end;
      }
      self.flight.drain_overflow_sack(sack_li, |seq, sent| {
        record_ack!(seq, sent);
      });
    }

    if batch.cnt > 0 && !reliable {
      self.rate_est.finalize_sample(&mut batch.rate_sample);
      self.pto_backoff = 0;
      if self.state == PathState::Draining && self.flight.is_empty() {
        self.state = PathState::Closed;
      }
      if self.lost_active != 0
        && let Some(ring) = self.lost_ring.as_ref()
      {
        let half_min_us = self.sensor.min_rtt_us() / 2;
        let now_us = (stamp_ns / 1_000) as u32;
        let mut mask = self.lost_active;
        while mask != 0 {
          let idx = mask.trailing_zeros() as usize;
          mask &= mask - 1;
          let entry = ring[idx];
          if now_us.wrapping_sub(entry.marked_us) >= LOST_ENTRY_TTL_US {
            self.lost_active &= !(1u32 << idx);
            continue;
          }
          let covered = seq_ahead(una, entry.seq)
            || sack_li
              .iter()
              .any(|r| r.len > 0 && entry.seq.wrapping_sub(r.start) < u32::from(r.len));
          if covered {
            self.lost_active &= !(1u32 << idx);
            let spurious = entry.retired_delta_us == UNSET_U32
              || now_us.wrapping_sub(entry.marked_us.wrapping_add(entry.retired_delta_us))
                < half_min_us;
            if spurious {
              reordered_cnt = reordered_cnt.saturating_add(1);
              reorder_at_ns = stamp_ns;
              self.lane[usize::from(!entry.lane_high)].refund_spurious_loss(u32::from(entry.size));
            }
          }
        }
      }
    }
    if reordered_cnt > 0
      && reorder_at_ns != UNSET_NS
      && stamp_ns.saturating_sub(reorder_at_ns) >= REORDER_MEMORY_NS
    {
      reordered_cnt = reordered_cnt.saturating_sub(1);
      reorder_at_ns = if reordered_cnt > 0 {
        stamp_ns
      } else {
        UNSET_NS
      };
    }
    self.reordered_cnt = reordered_cnt;
    self.reorder_at_ns = reorder_at_ns;
    self.highest_acked_seq = highest_acked;
    self.has_highest_acked = has_highest_acked;
    self.latest_acked_at_ns = latest_at_ns;
    if batch.cnt == 0 {
      false
    } else {
      self.delivered += u64::from(batch.high_byte + batch.smooth_byte);
      if batch.max_size > 0 {
        self
          .pmtud
          .on_data_ack(batch.max_size, batch.small_sent_ns, stamp_ns);
      }
      self.mark_local_loss_li(una, sack_li, rtx_avail, now, stamp_ns, batch);
      true
    }
  }

  #[expect(
    clippy::too_many_arguments,
    reason = "flat loss-scan hot path avoids per-packet state plumbing"
  )]
  fn mark_local_loss_li(
    &mut self,
    una: u32,
    sack_li: &[SackRange],
    rtx_avail: usize,
    now: Instant,
    now_ns: u64,
    batch: &mut AckBatch,
  ) {
    if self.reliable {
      return;
    }
    let cap = LOST_MAX.min(rtx_avail);
    if cap == 0 || sack_li.is_empty() {
      return;
    }
    let prefix_len = if sack_li.len() >= SACK_MAX {
      sack_li.len() - 1
    } else {
      sack_li.len()
    };
    let mut highest = una;
    for range in &sack_li[..prefix_len] {
      let mut end = range.start.wrapping_add(u32::from(range.len));
      if seq_ahead(end, self.seq) {
        end = self.seq;
      }
      if seq_ahead(end, highest) {
        highest = end;
      }
    }
    if highest == una {
      return;
    }
    let max_span = highest.wrapping_sub(una);
    if max_span <= REORDER_PKT || self.flight.is_empty() {
      return;
    }
    let limit = una.wrapping_add(max_span - REORDER_PKT);
    let mut cursor = una;
    let mut prev_start = una;
    let mut sorted = true;
    for range in &sack_li[..prefix_len] {
      if range.len == 0 {
        continue;
      }
      let r_start = range.start;
      let r_end = r_start.wrapping_add(u32::from(range.len));
      if !seq_ahead(r_end, una) {
        continue;
      }
      if seq_ahead(prev_start, r_start) {
        sorted = false;
        break;
      }
      prev_start = r_start;
      if seq_ahead(r_start, cursor) {
        let gap_end = if seq_ahead(r_start, limit) {
          limit
        } else {
          r_start
        };
        self.scan_loss_gap(cursor, gap_end, cap, now, now_ns, batch);
        if batch.lost.len() >= cap || !seq_ahead(limit, r_start) {
          return;
        }
      }
      if seq_ahead(r_end, cursor) {
        cursor = r_end;
      }
      if !seq_ahead(limit, cursor) {
        return;
      }
    }
    if sorted {
      self.scan_loss_gap(cursor, limit, cap, now, now_ns, batch);
    } else {
      self.scan_loss_gap(una, limit, cap, now, now_ns, batch);
    }
  }

  #[expect(
    clippy::too_many_arguments,
    reason = "flat loss-scan hot path avoids per-packet state plumbing"
  )]
  fn scan_loss_gap(
    &mut self,
    mut check: u32,
    mut end: u32,
    cap: usize,
    now: Instant,
    now_ns: u64,
    batch: &mut AckBatch,
  ) {
    const OVERFLOW_SCAN_MAX: u32 = 8192;
    if self.flight.is_empty() || !seq_ahead(end, check) {
      return;
    }
    if self.flight.overflow_is_empty()
      && let Some((head, tail)) = self.flight.ring_span()
    {
      if seq_ahead(head, check) {
        check = head;
      }
      if seq_ahead(end, tail) {
        end = tail;
      }
    } else if end.wrapping_sub(check) > OVERFLOW_SCAN_MAX {
      end = check.wrapping_add(OVERFLOW_SCAN_MAX);
    }
    while seq_ahead(end, check) && batch.lost.len() < cap {
      if self
        .flight
        .get(check)
        .is_some_and(|s| self.is_loss_eligible(check, s, now_ns))
        && let Some(sent) = self.flight.remove(check)
      {
        let repeat_loss = sent.reinject > 0 && !sent.is_tail_clone();
        self.lane_of_mut(sent.class).on_loss_detail(
          LossSample {
            now,
            pkt_num: u64::from(check),
            lost_byte: u32::from(sent.size),
            persistent: false,
          },
          repeat_loss,
        );
        if sent.kind == PacketKind::Data {
          batch.wnd_credit += u64::from(sent.size);
          self.record_lost(check, sent.size, sent.class.lane_high(), now_ns);
        }
        batch.lost.push((check, sent));
      }
      check = check.wrapping_add(1);
    }
  }

  pub fn loss_take_if_eligible(
    &mut self,
    seq: u32,
    persistent: bool,
    now: Instant,
    now_ns: u64,
  ) -> Option<SentPacket> {
    if !self
      .flight
      .get(seq)
      .is_some_and(|s| self.is_nack_eligible(s, now_ns))
    {
      return None;
    }
    self.loss_take(seq, persistent, now, now_ns)
  }

  pub fn loss_take(
    &mut self,
    seq: u32,
    persistent: bool,
    now: Instant,
    now_ns: u64,
  ) -> Option<SentPacket> {
    let sent = self.flight.remove(seq)?;
    if sent.kind == PacketKind::Data {
      self.record_lost(seq, sent.size, sent.class.lane_high(), now_ns);
    }
    let repeat_loss = sent.reinject > 0 && !sent.is_tail_clone();
    self.lane_of_mut(sent.class).on_loss_detail(
      LossSample {
        now,
        pkt_num: u64::from(seq),
        lost_byte: u32::from(sent.size),
        persistent,
      },
      repeat_loss,
    );
    Some(sent)
  }

  fn feed_lane(&mut self, meta: AckMeta, rtt: Duration) {
    let sample = AckSample {
      now: meta.now,
      pkt_num: u64::from(meta.highest),
      acked_byte: meta.byte,
      rtt,
      ack_delay: meta.ack_delay,
      delivered: self.delivered,
      delivered_time: meta.now,
    };
    self
      .lane_of_mut(meta.class)
      .on_ack_rate(sample, meta.rate, None, meta.app_limited);
  }

  /// Credits acked bytes to the owning lane when no clean RTT sample exists.
  pub fn credit_ack(&mut self, meta: AckMeta) {
    let srtt = self.sensor.srtt();
    self.feed_lane(meta, srtt);
  }

  /// Feeds one clean RTT sample into the shared sensor and the owning lane.
  pub fn on_rtt_sample(&mut self, meta: AckMeta, rtt: Duration) {
    self.sensor.on_rtt(rtt, meta.now_ns);
    self.feed_lane(meta, rtt);
  }

  /// Applies peer ACK_ECN counters to this path's sender-side congestion
  /// control. Only the CE delta drives window reduction, so retransmitted or
  /// duplicated ACKs never double-count a mark.
  pub fn apply_ecn_feedback(&mut self, ce: u64, now: Instant) {
    if ce == 0 {
      return;
    }
    let delta_ce = ce.saturating_sub(self.peer_ce_cnt);
    self.peer_ce_cnt = ce;
    if delta_ce == 0 || self.reliable {
      return;
    }
    for lane in &mut self.lane {
      lane.on_ecn_ce_cnt(now, delta_ce);
    }
  }
}
