use std::time::{Duration, Instant};

/// Shared delay + bandwidth sensor of one physical path.
///
/// Both congestion lanes of the path feed it, so a queuing burst caused by
/// the `Highspeed` foreground lane is immediately visible to the `Smooth`
/// lane as a rising `queue_delay`, without waiting for any packet drop.
#[derive(Clone, Copy, Debug)]
pub struct PathDelaySensor {
  srtt: Duration,
  rttvar: Duration,
  /// `(value, sampled_at)`; refreshed when stale so a route change re-learns.
  min_rtt: Option<(Duration, Instant)>,
  /// Estimated forward one-way delay: `srtt / 2`.
  owd: Duration,
  /// `srtt - min_rtt`: the pure queuing component of the round trip.
  queue_delay: Duration,
  /// Max-filtered delivered bandwidth, bytes per second.
  bw_bps: u64,
}

/// Window after which the `min_rtt` sample is dropped and re-learned.
const MIN_RTT_TTL: Duration = Duration::from_secs(60);
/// EWMA decay applied to the bandwidth max filter between samples.
const BW_DECAY_PP: u64 = 90; // percent
/// Bandwidth floor so a path never reports an unusable zero estimate.
const BW_FLOOR: u64 = 1_000;

impl PathDelaySensor {
  #[must_use]
  pub const fn new() -> Self {
    Self {
      srtt: Duration::ZERO,
      rttvar: Duration::ZERO,
      min_rtt: None,
      owd: Duration::ZERO,
      queue_delay: Duration::ZERO,
      bw_bps: 0,
    }
  }

  /// Feeds one RTT sample (receiver dwell already excluded via `ack_delay`).
  pub fn on_rtt(&mut self, rtt: Duration, now: Instant) {
    if self.srtt.is_zero() {
      self.srtt = rtt;
      self.rttvar = rtt / 2;
    } else {
      // srtt = (7*srtt + rtt)/8, rttvar = (3*rttvar + |srtt-rtt|)/4
      let diff = self.srtt.abs_diff(rtt);
      self.rttvar = (self.rttvar * 3 + diff) / 4;
      self.srtt = (self.srtt * 7 + rtt) / 8;
    }
    self.owd = self.srtt / 2;
    let stale = self
      .min_rtt
      .is_none_or(|(_, at)| now.saturating_duration_since(at) >= MIN_RTT_TTL);
    if stale || self.min_rtt.is_some_and(|(v, _)| rtt < v) {
      self.min_rtt = Some((rtt, now));
    }
    let floor = self.min_rtt.map_or(self.srtt, |(v, _)| v);
    self.queue_delay = self.srtt.saturating_sub(floor);
  }

  /// Feeds one delivered-rate sample in bytes per second.
  pub fn on_rate(&mut self, bps: u64) {
    self.bw_bps = self.bw_bps * BW_DECAY_PP / 100;
    if bps > self.bw_bps {
      self.bw_bps = bps;
    }
  }

  /// Smoothed RTT.
  #[must_use]
  pub const fn srtt(&self) -> Duration {
    self.srtt
  }

  /// RTT variance estimate.
  #[must_use]
  pub const fn rttvar(&self) -> Duration {
    self.rttvar
  }

  /// Base (minimum) RTT of the recent window.
  #[must_use]
  pub fn min_rtt(&self) -> Option<Duration> {
    self.min_rtt.map(|(v, _)| v)
  }

  /// Estimated forward one-way delay.
  #[must_use]
  pub const fn owd(&self) -> Duration {
    self.owd
  }

  /// Queuing delay above the measured floor.
  #[must_use]
  pub const fn queue_delay(&self) -> Duration {
    self.queue_delay
  }

  /// Max-filtered delivered bandwidth, bytes per second.
  #[must_use]
  pub fn bw_bps(&self) -> u64 {
    self.bw_bps.max(BW_FLOOR)
  }
}

impl Default for PathDelaySensor {
  fn default() -> Self {
    Self::new()
  }
}
