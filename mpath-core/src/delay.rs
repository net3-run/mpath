use std::{mem::size_of, time::Duration};

const UNSET_NS: u64 = u64::MAX;
const MIN_RTT_TTL_NS: u64 = 60 * 1_000_000_000;
const BW_DECAY_PP: u64 = 90;
const BW_FLOOR: u64 = 1_000;

/// Shared delay + bandwidth sensor of one physical path.
///
/// Stored compactly in microseconds/nanoseconds relative to `session.base` to
/// keep `LinkPath` cache-line friendly while preserving `Duration` accessors.
#[derive(Clone, Copy, Debug)]
pub struct PathDelaySensor {
  min_rtt_at_ns: u64,
  bw_bps: u64,
  srtt_us: u32,
  rttvar_us: u32,
  min_rtt_us: u32,
  owd_us: u32,
  queue_delay_us: u32,
}

const _: () = {
  assert!(size_of::<PathDelaySensor>() <= 48);
};

#[inline]
fn dur_to_nonzero_us(d: Duration) -> u32 {
  if d.is_zero() {
    0
  } else {
    u32::try_from(d.as_micros().max(1)).unwrap_or(u32::MAX)
  }
}

impl PathDelaySensor {
  #[must_use]
  pub const fn new() -> Self {
    Self {
      min_rtt_at_ns: UNSET_NS,
      bw_bps: 0,
      srtt_us: 0,
      rttvar_us: 0,
      min_rtt_us: 0,
      owd_us: 0,
      queue_delay_us: 0,
    }
  }

  /// Feeds one RTT sample (receiver dwell already excluded via `ack_delay`).
  pub fn on_rtt(&mut self, rtt: Duration, now_ns: u64) {
    let rtt_us = if rtt.is_zero() {
      1u64
    } else {
      u64::from(dur_to_nonzero_us(rtt))
    };
    if self.srtt_us == 0 {
      let s = u32::try_from(rtt_us).unwrap_or(u32::MAX);
      self.srtt_us = s;
      self.rttvar_us = s / 2;
    } else {
      let srtt = u64::from(self.srtt_us);
      let rttvar = u64::from(self.rttvar_us);
      let diff = srtt.abs_diff(rtt_us);
      self.rttvar_us = u32::try_from((rttvar * 3 + diff) / 4).unwrap_or(u32::MAX);
      self.srtt_us = u32::try_from((srtt * 7 + rtt_us) / 8).unwrap_or(u32::MAX);
    }
    self.owd_us = self.srtt_us / 2;
    let rtt_u32 = u32::try_from(rtt_us).unwrap_or(u32::MAX);
    let stale =
      self.min_rtt_at_ns == UNSET_NS || now_ns.saturating_sub(self.min_rtt_at_ns) >= MIN_RTT_TTL_NS;
    if stale || rtt_u32 < self.min_rtt_us {
      self.min_rtt_us = rtt_u32;
      self.min_rtt_at_ns = now_ns.min(UNSET_NS - 1);
    }
    let floor = if self.min_rtt_at_ns != UNSET_NS {
      self.min_rtt_us
    } else {
      self.srtt_us
    };
    self.queue_delay_us = self.srtt_us.saturating_sub(floor);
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
    Duration::from_micros(self.srtt_us as u64)
  }

  /// Smoothed RTT in microseconds.
  #[must_use]
  #[inline]
  pub const fn srtt_us(&self) -> u32 {
    self.srtt_us
  }

  /// RTT variance estimate.
  #[must_use]
  pub const fn rttvar(&self) -> Duration {
    Duration::from_micros(self.rttvar_us as u64)
  }

  /// Base (minimum) RTT of the recent window.
  #[must_use]
  pub const fn min_rtt(&self) -> Option<Duration> {
    if self.min_rtt_at_ns == UNSET_NS {
      None
    } else {
      Some(Duration::from_micros(self.min_rtt_us as u64))
    }
  }

  /// Base (minimum) RTT in microseconds (`0` if unmeasured).
  #[must_use]
  #[inline]
  pub const fn min_rtt_us(&self) -> u32 {
    if self.min_rtt_at_ns == UNSET_NS {
      0
    } else {
      self.min_rtt_us
    }
  }

  /// RTT variance in microseconds.
  #[must_use]
  #[inline]
  pub const fn rttvar_us(&self) -> u32 {
    self.rttvar_us
  }

  /// Estimated forward one-way delay.
  #[must_use]
  pub const fn owd(&self) -> Duration {
    Duration::from_micros(self.owd_us as u64)
  }

  /// Queuing delay above the measured floor.
  #[must_use]
  pub const fn queue_delay(&self) -> Duration {
    Duration::from_micros(self.queue_delay_us as u64)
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
