use std::time::Instant;

use mpath_cc::mul_div;

use super::{LOST_RING_LEN, LinkPath, REORDER_PKT, SentPacket, UNSET_NS, UNSET_U32};
use crate::class::StreamClass;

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

impl LinkPath {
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
