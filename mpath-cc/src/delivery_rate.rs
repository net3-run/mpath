use crate::num::mul_div;

/// Per-packet delivery-rate snapshot captured at transmission time
/// (`draft-cheng-iccrg-delivery-rate-estimation`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PktRateState {
  pub delivered: u64,
  pub first_sent_delta_us: u32,
  pub delivered_delta_us: u32,
  pub app_limited: bool,
}

/// Completed delivery-rate measurement for one ACK batch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RateSample {
  pub delivery_rate: u64,
  pub delivered: u64,
  pub prior_delivered: u64,
  pub interval_us: u64,
  pub send_elapsed_us: u64,
  pub ack_elapsed_us: u64,
  pub is_app_limited: bool,
  pub valid: bool,
}

#[inline]
const fn seq_gt(a: u32, b: u32) -> bool {
  (a.wrapping_sub(b) as i32) > 0
}

/// ACK-compression-immune BBRv3 delivery rate estimator without heap allocation or `Instant` bloat.
#[derive(Clone, Copy, Debug)]
pub struct DeliveryRateEstimator {
  delivered: u64,
  delivered_ns: u64,
  first_sent_ns: u64,
  app_limited_seq: u32,
  largest_acked_seq: u32,
  last_sent_seq: u32,
  is_app_limited: bool,
  has_largest_acked: bool,
  has_sent: bool,
}

impl Default for DeliveryRateEstimator {
  fn default() -> Self {
    Self::new()
  }
}

impl DeliveryRateEstimator {
  #[must_use]
  pub const fn new() -> Self {
    Self {
      delivered: 0,
      delivered_ns: 0,
      first_sent_ns: 0,
      app_limited_seq: 0,
      largest_acked_seq: 0,
      last_sent_seq: 0,
      is_app_limited: false,
      has_largest_acked: false,
      has_sent: false,
    }
  }

  /// Total delivered bytes accumulated across acknowledged packets.
  #[must_use]
  #[inline]
  pub const fn delivered(&self) -> u64 {
    self.delivered
  }

  /// True while the path is application-limited until `largest_acked` passes `app_limited_seq`.
  #[must_use]
  #[inline]
  pub const fn is_app_limited(&self) -> bool {
    self.is_app_limited
  }

  /// Marks or clears application-limited flight starting after the latest sent seq.
  #[inline]
  pub const fn set_app_limited(&mut self, app_limited: bool) {
    self.is_app_limited = app_limited;
    if app_limited {
      self.app_limited_seq = self.last_sent_seq;
    }
  }

  /// Captures connection delivery baselines onto the packet right as it leaves the sender.
  #[inline]
  pub fn on_packet_sent(&mut self, seq: u32, sent_ns: u64, inflight_zero: bool) -> PktRateState {
    if inflight_zero || !self.has_sent {
      self.first_sent_ns = sent_ns;
      self.delivered_ns = sent_ns;
      self.has_sent = true;
    }
    self.last_sent_seq = seq;
    let first_sent_delta_us =
      (sent_ns.saturating_sub(self.first_sent_ns) / 1_000).min(u64::from(u32::MAX)) as u32;
    let delivered_delta_us =
      (sent_ns.saturating_sub(self.delivered_ns) / 1_000).min(u64::from(u32::MAX)) as u32;
    PktRateState {
      delivered: self.delivered,
      first_sent_delta_us,
      delivered_delta_us,
      app_limited: self.is_app_limited,
    }
  }

  /// Advances `delivered` and updates `rs` from the newest-sent packet acknowledged in this batch.
  #[inline]
  #[expect(
    clippy::too_many_arguments,
    reason = "flat scalar args keep this hot-path estimator allocation-free"
  )]
  pub fn on_packet_acked(
    &mut self,
    seq: u32,
    size: u64,
    sent_ns: u64,
    pkt_state: PktRateState,
    ack_now_ns: u64,
    rs: &mut RateSample,
  ) {
    self.delivered = self.delivered.saturating_add(size);
    self.delivered_ns = ack_now_ns;

    if !rs.valid
      || pkt_state.delivered > rs.prior_delivered
      || (pkt_state.delivered == rs.prior_delivered
        && u64::from(pkt_state.first_sent_delta_us) >= rs.send_elapsed_us)
    {
      rs.prior_delivered = pkt_state.delivered;
      rs.is_app_limited = pkt_state.app_limited;
      rs.send_elapsed_us = u64::from(pkt_state.first_sent_delta_us);
      let pkt_deliv_ns = sent_ns.saturating_sub(u64::from(pkt_state.delivered_delta_us) * 1_000);
      rs.ack_elapsed_us = ack_now_ns.saturating_sub(pkt_deliv_ns) / 1_000;
      rs.valid = true;
      self.first_sent_ns = self.first_sent_ns.max(sent_ns);
    }

    if !self.has_largest_acked || seq_gt(seq, self.largest_acked_seq) {
      self.largest_acked_seq = seq;
      self.has_largest_acked = true;
    }
  }

  /// Finalizes `rs.delivery_rate` across `max(send_elapsed, ack_elapsed)`.
  #[inline]
  pub fn finalize_sample(&mut self, rs: &mut RateSample) {
    if self.is_app_limited
      && self.has_largest_acked
      && seq_gt(self.largest_acked_seq, self.app_limited_seq)
    {
      self.is_app_limited = false;
    }
    if !rs.valid {
      return;
    }
    rs.delivered = self.delivered.saturating_sub(rs.prior_delivered);
    rs.interval_us = rs.send_elapsed_us.max(rs.ack_elapsed_us);
    if rs.interval_us > 0 && rs.delivered > 0 {
      rs.delivery_rate = mul_div(rs.delivered, 1_000_000, rs.interval_us);
    } else {
      rs.delivery_rate = 0;
    }
  }

  /// Resets anchor timestamps after a path-wide timeout.
  #[inline]
  pub const fn on_timeout(&mut self, now_ns: u64) {
    self.first_sent_ns = now_ns;
    self.delivered_ns = now_ns;
    self.is_app_limited = false;
    self.has_sent = true;
  }
}
