use std::time::{Duration, Instant};

use super::CoreState;
use crate::{
  num::mul_div,
  sample::{AckSample, LossSample},
};

const LOSS_WIN_FLOOR_NS: u64 = 20_000_000;
const QUIET_DECAY_CAP: u64 = 16;
const QUIET_RESET_THRESHOLD: u64 = 8;

#[inline]
fn ratio_ppm(lost: u64, total: u64) -> u32 {
  let raw = mul_div(lost, 1_000_000, total.max(1));
  u32::try_from(raw.min(1_000_000)).unwrap_or(1_000_000)
}

#[inline]
const fn ewma_step(prev: u32, sample: u32) -> u32 {
  (prev.saturating_mul(7).saturating_add(sample)) / 8
}

#[inline]
fn span_ns(srtt: Duration) -> u64 {
  u64::try_from(srtt.as_nanos())
    .unwrap_or(u64::MAX)
    .max(LOSS_WIN_FLOOR_NS)
}

impl CoreState {
  fn maybe_roll_loss_window(&mut self, now: Instant) {
    let span = span_ns(self.srtt);
    let now_ns = self.rel_ns(now);
    let elapsed = now_ns.saturating_sub(self.loss_win_start_ns);
    if elapsed < span {
      return;
    }
    let win_cnt = (elapsed / span.max(1)).max(1);
    if self.win_acked > 0 || self.win_lost > 0 {
      let denom_acked = if self.win_acked > 0 {
        self.win_acked
      } else {
        self.prev_win_acked
      };
      let total = denom_acked.saturating_add(self.win_lost);
      let sample_ppm = ratio_ppm(self.win_lost, total);
      self.last_win_loss_ppm = sample_ppm;
      self.last_win_total = total;
      self.ewma_loss_ppm = ewma_step(self.ewma_loss_ppm, sample_ppm);
      // Keep the most recent non-zero ACK baseline so pure-PTO or cross-path
      // recovery windows do not collapse the denominator to zero.
      if self.win_acked > 0 {
        self.prev_win_acked = self.win_acked;
      }
      self.win_acked = 0;
      self.win_lost = 0;
    }
    let extra_quiet = win_cnt.saturating_sub(1);
    if extra_quiet > 0 {
      let decay_step = extra_quiet.min(QUIET_DECAY_CAP);
      for _ in 0..decay_step {
        self.ewma_loss_ppm = ewma_step(self.ewma_loss_ppm, 0);
      }
      self.last_win_loss_ppm = 0;
      self.last_win_total = 0;
      if extra_quiet >= QUIET_RESET_THRESHOLD {
        self.prev_win_acked = 0;
      }
    }
    self.loss_win_start_ns = now_ns;
    self.loss_ppm = self.ewma_loss_ppm;
  }

  fn refresh_loss_ppm(&mut self) {
    if self.win_lost == 0 {
      self.loss_ppm = self.ewma_loss_ppm;
      return;
    }
    let denom_acked = self.win_acked.max(self.prev_win_acked);
    let cur_total = self.win_lost.saturating_add(denom_acked);
    let cur_ppm = ratio_ppm(self.win_lost, cur_total);
    self.loss_ppm = ewma_step(self.ewma_loss_ppm, cur_ppm);
  }

  /// Unsmoothed `(loss_ppm, total_byte)` of the active RTT loss window,
  /// falling back to the most recently completed window right after rollover.
  #[must_use]
  #[inline]
  pub fn round_loss(&self) -> (u32, u64) {
    if self.win_lost > 0 {
      let denom_acked = self.win_acked.max(self.prev_win_acked);
      let total = self.win_lost.saturating_add(denom_acked);
      (ratio_ppm(self.win_lost, total), total)
    } else {
      (self.last_win_loss_ppm, self.last_win_total)
    }
  }

  /// Unsmoothed `(loss_ppm, total_byte)` strictly from the current active RTT
  /// window without `prev_win_acked` dilution, for rapid policer cliff detection.
  #[must_use]
  #[inline]
  pub fn live_round_loss(&self) -> (u32, u64) {
    if self.win_acked > 0 && self.win_lost > 0 {
      let total = self.win_acked.saturating_add(self.win_lost);
      (ratio_ppm(self.win_lost, total), total)
    } else {
      (0, 0)
    }
  }

  /// Baseline prior-window loss rate (ppm) uncontaminated by the live window.
  #[must_use]
  #[inline]
  pub const fn base_loss_ppm(&self) -> u32 {
    if self.last_win_loss_ppm >= self.ewma_loss_ppm {
      self.last_win_loss_ppm
    } else {
      self.ewma_loss_ppm
    }
  }

  /// Records one ACK sample across RTT estimation and the RTT-window loss rate.
  #[inline]
  pub fn note_ack(&mut self, sample: &AckSample) -> bool {
    let acked = u64::from(sample.acked_byte);
    self.inflight = self.inflight.saturating_sub(acked);
    self.ack_delay = sample.ack_delay;
    let improved = self.note_rtt(sample.rtt);
    self.maybe_roll_loss_window(sample.now);
    self.win_acked = self.win_acked.saturating_add(acked);
    self.refresh_loss_ppm();
    improved
  }

  /// Aggregates packet losses inside an RTT window rather than resetting the
  /// acked denominator per lost packet in the same burst.
  #[inline]
  pub fn note_loss(&mut self, sample: &LossSample) {
    let lost = u64::from(sample.lost_byte);
    self.inflight = self.inflight.saturating_sub(lost);
    self.maybe_roll_loss_window(sample.now);
    self.win_lost = self.win_lost.saturating_add(lost);
    self.refresh_loss_ppm();
  }

  /// Reverses an earlier loss accounting charge when a late ACK proves the
  /// packet was only reordered; `inflight` was already deducted once on loss.
  #[inline]
  pub fn refund_spurious_loss(&mut self, byte: u32) {
    self.win_lost = self.win_lost.saturating_sub(u64::from(byte));
    self.refresh_loss_ppm();
  }
}
