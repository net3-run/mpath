use std::time::{Duration, Instant};

use mpath_cc::{AckSample, LossSample};

use super::{LOST_ENTRY_TTL, LinkPath, PathState, SentPacket};
use crate::{
  class::StreamClass,
  config::MTU_MIN,
  wire::{PacketKind, SACK_MAX, SackRange, SkipSeq, seq_ahead},
};

/// Cap on sender-side locally detected holes per ack batch.
pub(crate) const LOST_MAX: usize = 32;
/// Reordering threshold (in packets) before SACK holes declare loss.
pub(crate) const REORDER_PKT: u32 = 3;
/// Quiet span after which one observed reorder event is forgotten, so a healed
/// path returns to the fast monotonic-loss rule instead of staying conservative.
const REORDER_MEMORY: Duration = Duration::from_secs(2);

/// Per-lane confirmation totals of one ack batch, keeping the congestion
/// lanes independently accounted.
#[derive(Default)]
pub struct AckBatch {
  pub cnt: usize,
  pub high_byte: u32,
  pub smooth_byte: u32,
  pub high_seq: Option<u32>,
  pub smooth_seq: Option<u32>,
  /// Send instant of the newest RTT-eligible clean (single-transmission)
  /// packet, or `None` when this batch produced no usable RTT sample.
  pub high_at: Option<Instant>,
  pub smooth_at: Option<Instant>,
  /// Peer-window bytes freed by confirmed or loss-taken data packets.
  pub wnd_credit: u64,
  /// Largest confirmed data datagram size, feeding PMTUD blackhole recovery.
  pub max_size: u16,
  /// Newest send instant of an acknowledged small (`<= MTU_MIN`) data datagram.
  pub small_sent_at: Option<Instant>,
  /// Packets the ack proves lost: holes below the highest sacked seq.
  pub lost: Vec<(u32, SentPacket)>,
  /// Original seqs to retire on the receiver (cross-path repairs acked).
  pub retired: Vec<SkipSeq>,
}

/// Per-lane metadata passed when feeding an ack or RTT sample into `LinkPath`.
#[derive(Clone, Copy)]
pub struct AckMeta {
  pub class: StreamClass,
  pub byte: u32,
  pub highest: u32,
  pub ack_delay: Duration,
  pub app_limited: bool,
  pub now: Instant,
}

impl AckBatch {
  fn feed(&mut self, sent: &SentPacket, seq: u32, rtt_eligible: bool) {
    self.cnt += 1;
    if sent.kind == PacketKind::Data {
      self.wnd_credit += u64::from(sent.size);
      self.max_size = self.max_size.max(sent.size);
      if sent.size <= MTU_MIN && self.small_sent_at.is_none_or(|t| sent.at > t) {
        self.small_sent_at = Some(sent.at);
      }
    }
    if let Some(skip) = sent.retire_skip {
      self.retired.push(skip);
    }
    if sent.class.lane_high() {
      self.high_byte += u32::from(sent.size);
      if self.high_seq.is_none_or(|h| seq_ahead(seq, h)) {
        self.high_seq = Some(seq);
      }
      if rtt_eligible && sent.reinject == 0 && self.high_at.is_none_or(|at| sent.at > at) {
        self.high_at = Some(sent.at);
      }
    } else {
      self.smooth_byte += u32::from(sent.size);
      if self.smooth_seq.is_none_or(|h| seq_ahead(seq, h)) {
        self.smooth_seq = Some(seq);
      }
      if rtt_eligible && sent.reinject == 0 && self.smooth_at.is_none_or(|at| sent.at > at) {
        self.smooth_at = Some(sent.at);
      }
    }
  }
}

impl LinkPath {
  /// Applies one ack frame to the flight table: drains the cumulative space
  /// plus the selective ranges, tallied per lane. Returns `None` when
  /// nothing was newly confirmed.
  #[must_use]
  pub fn apply_ack(
    &mut self,
    una: u32,
    sack_li: &[SackRange],
    rtx_avail: usize,
    same_path: bool,
    now: Instant,
  ) -> Option<AckBatch> {
    let mut batch = AckBatch::default();
    let mut reordered_cnt = self.reordered_cnt;
    let mut reorder_at = self.reorder_at;
    let mut highest_acked = self.highest_acked_seq;
    let mut latest_at = self.latest_acked_at;
    let mut note = |seq: u32, sent: &SentPacket| {
      if same_path
        && sent.kind == PacketKind::Data
        && sent.class != StreamClass::Control
        && !sent.is_seq_reused()
        && !sent.is_tail_clone()
      {
        if let Some(prev) = highest_acked {
          if seq_ahead(prev, seq) {
            reordered_cnt = reordered_cnt.saturating_add(1);
            reorder_at = Some(now);
          } else {
            highest_acked = Some(seq);
          }
        } else {
          highest_acked = Some(seq);
        }
        if latest_at.is_none_or(|t| sent.at > t) {
          latest_at = Some(sent.at);
        }
      }
    };
    // RFC 9002 §5.1: only packets strictly ahead of the highest sequence
    // acknowledged before this frame produce clean RTT samples. Packets
    // retired by a cumulative `una` sweep that follows a SACK truncation
    // may have been sent long ago, so their instants would inflate SRTT.
    let prev_highest = self.highest_acked_seq;
    self.flight.drain_below(una, |seq, sent| {
      let rtt_eligible = prev_highest.is_none_or(|prev| seq_ahead(seq, prev));
      note(seq, sent);
      batch.feed(sent, seq, rtt_eligible);
    });
    if !self.flight.is_empty() {
      if let Some((head, tail)) = self.flight.ring_span() {
        for range in sack_li {
          if self.flight.ring_span().is_none() {
            break;
          }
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
          let end = if seq_ahead(tail, r_end) { r_end } else { tail };
          let clamped_len = end.wrapping_sub(start);
          for off in 0..clamped_len {
            let seq = start.wrapping_add(off);
            if let Some(sent) = self.flight.remove_ring(seq) {
              let rtt_eligible = prev_highest.is_none_or(|prev| seq_ahead(seq, prev));
              note(seq, &sent);
              batch.feed(&sent, seq, rtt_eligible);
            }
          }
        }
      }
      self.flight.drain_overflow_sack(sack_li, |seq, sent| {
        let rtt_eligible = prev_highest.is_none_or(|prev| seq_ahead(seq, prev));
        note(seq, sent);
        batch.feed(sent, seq, rtt_eligible);
      });
    }
    if batch.cnt > 0 && !self.reliable {
      self.pto_backoff = 0;
      if self.state == PathState::Draining && self.flight.is_empty() {
        self.state = PathState::Closed;
      }
      if self.lost_active != 0 {
        let half_min = self.sensor.min_rtt().unwrap_or(Duration::ZERO) / 2;
        let mut mask = self.lost_active;
        while mask != 0 {
          let idx = mask.trailing_zeros() as usize;
          mask &= mask - 1;
          let (lseq, lsize, lhigh, lmarked, lretired) = self.lost_ring[idx];
          if now.saturating_duration_since(lmarked) >= LOST_ENTRY_TTL {
            self.lost_active &= !(1u32 << idx);
            continue;
          }
          let covered = seq_ahead(una, lseq)
            || sack_li
              .iter()
              .any(|r| r.len > 0 && lseq.wrapping_sub(r.start) < u32::from(r.len));
          if covered {
            self.lost_active &= !(1u32 << idx);
            if lretired.is_none_or(|ret| now.saturating_duration_since(ret) < half_min) {
              reordered_cnt = reordered_cnt.saturating_add(1);
              reorder_at = Some(now);
              self.lane[usize::from(!lhigh)].refund_spurious_loss(u32::from(lsize));
            }
          }
        }
      }
    }
    if reordered_cnt > 0
      && reorder_at.is_some_and(|at| now.saturating_duration_since(at) >= REORDER_MEMORY)
    {
      reordered_cnt = reordered_cnt.saturating_sub(1);
      reorder_at = (reordered_cnt > 0).then_some(now);
    }
    self.reordered_cnt = reordered_cnt;
    self.reorder_at = reorder_at;
    self.highest_acked_seq = highest_acked;
    self.latest_acked_at = latest_at;
    if batch.cnt == 0 {
      None
    } else {
      self.delivered += u64::from(batch.high_byte + batch.smooth_byte);
      if batch.max_size > 0 {
        self
          .pmtud
          .on_data_ack(batch.max_size, batch.small_sent_at, now);
      }
      self.mark_local_loss_li(una, sack_li, rtx_avail, now, &mut batch);
      Some(batch)
    }
  }

  /// Sender-side loss detection: any in-flight seq sufficiently below the
  /// highest contiguous sacked seq and outside the sacked ranges has been
  /// proven lost. Truncated SACK tails are excluded so omitted middle ranges
  /// never trigger spurious losses.
  fn mark_local_loss_li(
    &mut self,
    una: u32,
    sack_li: &[SackRange],
    rtx_avail: usize,
    now: Instant,
    batch: &mut AckBatch,
  ) {
    if self.reliable {
      return;
    }
    let cap = LOST_MAX.min(rtx_avail);
    if cap == 0 || sack_li.is_empty() {
      return;
    }
    // When `sack_li` hits `SACK_MAX`, the final entry is the newest tail after
    // a possible omission gap; stop local hole scanning before that gap.
    let prefix_len = if sack_li.len() >= SACK_MAX {
      sack_li.len() - 1
    } else {
      sack_li.len()
    };
    let mut highest = una;
    for range in &sack_li[..prefix_len] {
      let end = range.start.wrapping_add(u32::from(range.len));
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
        self.scan_loss_gap(cursor, gap_end, cap, now, batch);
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
      self.scan_loss_gap(cursor, limit, cap, now, batch);
    } else {
      self.scan_loss_gap(una, limit, cap, now, batch);
    }
  }

  /// Scans an unsacked gap `[check, end)` clamped to live ring bounds for eligible lost packets.
  fn scan_loss_gap(
    &mut self,
    mut check: u32,
    mut end: u32,
    cap: usize,
    now: Instant,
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
        .is_some_and(|s| self.is_loss_eligible(check, s, now))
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
          self.record_lost(check, sent.size, sent.class.lane_high(), now);
        }
        batch.lost.push((check, sent));
      }
      check = check.wrapping_add(1);
    }
  }

  /// Loss event for one seq an explicit SNACK/NACK reported, subject to the
  /// lighter peer-driven RACK gate.
  pub fn loss_take_if_eligible(
    &mut self,
    seq: u32,
    persistent: bool,
    now: Instant,
  ) -> Option<SentPacket> {
    if !self
      .flight
      .get(seq)
      .is_some_and(|s| self.is_nack_eligible(s, now))
    {
      return None;
    }
    self.loss_take(seq, persistent, now)
  }

  /// Loss event for one seq: feeds the owning lane and hands back the
  /// retained body for reinjection.
  pub fn loss_take(&mut self, seq: u32, persistent: bool, now: Instant) -> Option<SentPacket> {
    let sent = self.flight.remove(seq)?;
    if sent.kind == PacketKind::Data {
      self.record_lost(seq, sent.size, sent.class.lane_high(), now);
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
      .on_ack_with(sample, None, meta.app_limited);
  }

  /// Credits acked bytes to the owning lane when no clean RTT sample exists.
  pub fn credit_ack(&mut self, meta: AckMeta) {
    let srtt = self.sensor.srtt();
    self.feed_lane(meta, srtt);
  }

  /// Feeds one clean RTT sample into the shared sensor and the owning lane.
  pub fn on_rtt_sample(&mut self, meta: AckMeta, rtt: Duration) {
    self.sensor.on_rtt(rtt, meta.now);
    self.feed_lane(meta, rtt);
  }
}
