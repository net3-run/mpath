use std::{mem::size_of, time::Duration};

use super::UNSET_NS;
use crate::config::MTU_MIN;

/// Default spacing between retries before an RTT sample is available.
const PROBE_RETRY_DEFAULT_US: u32 = 500_000;
/// Lower and upper bounds on RTT-adaptive probe retries (`3 * srtt`).
const PROBE_RETRY_MIN_US: u32 = 100_000;
const PROBE_RETRY_MAX_US: u32 = 1_000_000;
/// Attempts per probe size before it is marked unusable.
const PROBE_TRY_MAX: u8 = 2;
/// Minimum search granularity; avoids wasting RTTs climbing by tiny increments.
const MIN_STEP: u16 = 16;
/// Common link MTU plateaus tested before binary bisecting (`IPv6/tunnel`, `WireGuard/IPsec`, `min IPv6`).
const PLATEAU_LI: [u16; 3] = [1452, 1380, 1280];
/// Consecutive large-only data losses (with small traffic succeeding) required for fast blackhole trigger.
const BLACKHOLE_LOSS_THRESH: u8 = 3;
/// Fallback span without any large-datagram progress before blackhole shedding fires on the clock.
const BLACKHOLE_SPAN_NS: u64 = 2_000_000_000;
/// Escalating settle intervals after a blackhole fallback before probing upward again.
const BLACKHOLE_RETRY_NS_LI: [u64; 4] =
  [3_000_000_000, 8_000_000_000, 15_000_000_000, 30_000_000_000];
/// Idle re-check interval once the climb settled below the ceiling.
const RECHECK_SPAN_NS: u64 = 15_000_000_000;

/// Per-path RFC 8899 DPLPMTUD state machine stored with relative nanosecond stamps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PmtudState {
  token: u64,
  sent_at_ns: u64,
  blackhole_since_ns: u64,
  last_large_ack_ns: u64,
  last_small_ack_ns: u64,
  lo_since_ns: u64,
  ready_at_ns: u64,
  recheck_at_ns: u64,
  small_probe_ts_us: u32,
  retry_span_us: u32,
  lo: u16,
  hi: u16,
  probe_size: u16,
  try_cnt: u8,
  large_loss_cnt: u8,
  blackhole_backoff: u8,
}

const _: () = {
  assert!(size_of::<PmtudState>() <= 88);
};

impl PmtudState {
  /// State for a path whose current datagram budget is `base`.
  #[must_use]
  pub const fn new(base: u16, now_ns: u64) -> Self {
    let stamp = if now_ns < UNSET_NS {
      now_ns
    } else {
      UNSET_NS - 1
    };
    Self {
      token: 0,
      sent_at_ns: UNSET_NS,
      blackhole_since_ns: UNSET_NS,
      last_large_ack_ns: stamp,
      last_small_ack_ns: UNSET_NS,
      lo_since_ns: stamp,
      ready_at_ns: UNSET_NS,
      recheck_at_ns: UNSET_NS,
      small_probe_ts_us: 0,
      retry_span_us: PROBE_RETRY_DEFAULT_US,
      lo: if base < MTU_MIN { MTU_MIN } else { base },
      hi: u16::MAX,
      probe_size: 0,
      try_cnt: 0,
      large_loss_cnt: 0,
      blackhole_backoff: 0,
    }
  }

  /// Largest datagram size confirmed delivered on this path.
  #[must_use]
  pub const fn lo(&self) -> u16 {
    self.lo
  }

  /// RTT-adaptive probe timeout: `clamp(3 * srtt, 100ms..=1000ms)` (or `500ms` before first RTT).
  #[inline]
  fn probe_retry_us(srtt: Duration) -> u32 {
    if srtt.is_zero() {
      PROBE_RETRY_DEFAULT_US
    } else {
      u32::try_from(srtt.saturating_mul(3).as_micros())
        .unwrap_or(PROBE_RETRY_MAX_US)
        .clamp(PROBE_RETRY_MIN_US, PROBE_RETRY_MAX_US)
    }
  }

  /// Selects the next upward probe size strictly above `self.lo + MIN_STEP - 1`
  /// and strictly below `self.hi`, walking common plateaus before bisecting.
  #[must_use]
  fn next_probe_size(&self, ceiling: u16) -> Option<u16> {
    if self.lo >= ceiling {
      return None;
    }
    if self.hi == u16::MAX {
      return (ceiling.saturating_sub(self.lo) >= MIN_STEP).then_some(ceiling);
    }
    let hi = self.hi.min(ceiling.saturating_add(1));
    if hi.saturating_sub(self.lo) < MIN_STEP {
      return None;
    }
    for &plateau in &PLATEAU_LI {
      if plateau <= ceiling && plateau < self.hi && plateau >= self.lo.saturating_add(MIN_STEP) {
        return Some(plateau);
      }
    }
    let mid = self.lo.saturating_add(hi.saturating_sub(self.lo) / 2);
    (mid > self.lo && mid < self.hi && mid <= ceiling).then_some(mid)
  }

  /// Next probe size the caller should emit now, if any.
  #[must_use]
  pub fn poll(&mut self, now_ns: u64, ceiling: u16, srtt: Duration) -> Option<u16> {
    let retry_us = Self::probe_retry_us(srtt);
    if self.probe_size != 0 {
      let sent = if self.sent_at_ns != UNSET_NS {
        self.sent_at_ns
      } else {
        now_ns
      };
      let retry_at = sent.saturating_add(u64::from(self.retry_span_us) * 1_000);
      if now_ns < retry_at {
        return None;
      }
      self.try_cnt = self.try_cnt.saturating_add(1);
      if self.try_cnt < PROBE_TRY_MAX {
        self.retry_span_us = retry_us;
        return Some(self.probe_size);
      }
      let failed = self.probe_size;
      self.reset_probe();
      self.hi = self.hi.min(failed);
      self.ready_at_ns = now_ns.min(UNSET_NS - 1);
    }
    if self.recheck_at_ns != UNSET_NS && now_ns >= self.recheck_at_ns {
      // The link may have grown since the last climb; reopen the window.
      self.hi = u16::MAX;
      self.recheck_at_ns = UNSET_NS;
    }
    if self.lo >= ceiling {
      self.ready_at_ns = UNSET_NS;
      self.recheck_at_ns = UNSET_NS;
      return None;
    }
    if self.ready_at_ns != UNSET_NS && now_ns < self.ready_at_ns {
      return None;
    }
    let Some(next) = self.next_probe_size(ceiling) else {
      self.settle(now_ns, ceiling);
      return None;
    };
    self.probe_size = next;
    self.retry_span_us = retry_us;
    Some(next)
  }

  /// Records the emitted probe before its ack can arrive.
  pub fn on_sent(&mut self, size: u16, token: u64, now_ns: u64) {
    self.probe_size = size;
    self.token = token;
    self.sent_at_ns = now_ns.min(UNSET_NS - 1);
  }

  /// Drops an in-flight probe that could not be emitted, so backpressure does
  /// not consume a probe attempt.
  pub fn abort(&mut self) {
    self.reset_probe();
  }

  /// Confirms a probe ack; returns the new verified size when it grew.
  pub fn on_ack(&mut self, token: u64, now_ns: u64) -> Option<u16> {
    if token == 0 || token != self.token || self.probe_size == 0 {
      return None;
    }
    let stamp = now_ns.min(UNSET_NS - 1);
    let size = self.probe_size;
    let prev = self.lo;
    self.reset_probe();
    self.lo = self.lo.max(size);
    if self.lo > prev {
      self.lo_since_ns = stamp;
    }
    self.last_large_ack_ns = stamp;
    self.reset_blackhole();
    self.blackhole_backoff = 0;
    self.ready_at_ns = stamp;
    self.recheck_at_ns = UNSET_NS;
    (self.lo > prev).then_some(self.lo)
  }

  /// Applies a synchronous/local `EMSGSIZE` rejection to shrink `hi` in 0 RTT;
  /// returns `true` if `lo` itself had to drop below `failed_size`.
  pub fn on_emsgsize(&mut self, failed_size: u16, now_ns: u64) -> bool {
    if failed_size <= MTU_MIN {
      return false;
    }
    let stamp = now_ns.min(UNSET_NS - 1);
    let tightened = failed_size < self.hi;
    if tightened {
      self.hi = failed_size;
      self.recheck_at_ns = UNSET_NS;
      self.ready_at_ns = stamp;
    }
    if self.probe_size >= failed_size {
      self.reset_probe();
      self.ready_at_ns = stamp;
    }
    if self.lo >= failed_size {
      self.lo = MTU_MIN;
      self.lo_since_ns = stamp;
      self.reset_blackhole();
      self.recheck_at_ns = UNSET_NS;
      self.ready_at_ns = stamp;
      return true;
    }
    false
  }

  /// Updates large vs small data confirmation tracking for blackhole disambiguation.
  #[inline]
  pub fn on_data_ack(&mut self, max_size: u16, small_sent_ns: u64, now_ns: u64) {
    let stamp = now_ns.min(UNSET_NS - 1);
    if max_size > MTU_MIN {
      self.last_large_ack_ns = stamp;
      self.reset_blackhole();
      self.blackhole_backoff = 0;
    } else if small_sent_ns != UNSET_NS && small_sent_ns >= self.lo_since_ns {
      self.last_small_ack_ns = stamp;
    }
  }

  /// Records one lost Data packet without immediately triggering blackhole
  /// collapse, so a same-batch small-packet loss cancels false suspicion first.
  pub fn record_data_loss(&mut self, size: u16, sent_ns: u64, now_ns: u64) {
    if self.lo <= MTU_MIN || sent_ns < self.lo_since_ns {
      return;
    }
    if size <= MTU_MIN {
      self.reset_blackhole();
      return;
    }
    let stamp = now_ns.min(UNSET_NS - 1);
    if self.blackhole_since_ns == UNSET_NS || self.last_large_ack_ns >= self.blackhole_since_ns {
      self.blackhole_since_ns = stamp;
      self.large_loss_cnt = 1;
    } else {
      self.large_loss_cnt = self.large_loss_cnt.saturating_add(1);
    }
  }

  /// True when large-only losses need a small forward packet to confirm that
  /// the path still carries traffic below the current MTU.
  #[must_use]
  pub fn needs_small_probe(&self, now_ns: u64, now_us: u32) -> bool {
    if self.lo <= MTU_MIN || self.large_loss_cnt < BLACKHOLE_LOSS_THRESH {
      return false;
    }
    if self.last_small_ack_ns != UNSET_NS
      && now_ns.saturating_sub(self.last_small_ack_ns) <= BLACKHOLE_SPAN_NS
    {
      return false;
    }
    self.small_probe_ts_us == 0
      || (now_us.wrapping_sub(self.small_probe_ts_us) & 0x7FFF_FFFF)
        >= self.retry_span_us.max(100_000)
  }

  /// Records that a small confirmation ping was emitted.
  pub fn note_small_probe_sent(&mut self, ts_us: u32) {
    self.small_probe_ts_us = ts_us;
  }

  /// Records a forwarded small packet echoed by the peer.
  ///
  /// Only the echo of the latest confirmation ping is accepted, so a stale or
  /// unrelated Pong cannot satisfy the fast blackhole path.
  pub fn note_small_probe_ack(&mut self, ts_us: u32, now_ns: u64) {
    if ts_us == 0 || ts_us != self.small_probe_ts_us {
      return;
    }
    self.last_small_ack_ns = now_ns.min(UNSET_NS - 1);
  }

  /// Evaluates both the fast mixed-traffic trigger (`>= 3` large losses while
  /// small packets are still ACKed) and the 2s clock-driven bulk-traffic fallback.
  pub fn poll_blackhole(&mut self, now_ns: u64) -> bool {
    if self.lo <= MTU_MIN {
      self.reset_blackhole();
      return false;
    }
    let since = self.blackhole_since_ns;
    if since == UNSET_NS {
      return false;
    }
    if self.last_large_ack_ns >= since {
      self.reset_blackhole();
      return false;
    }
    let mixed_proven = self.large_loss_cnt >= BLACKHOLE_LOSS_THRESH
      && self.last_small_ack_ns != UNSET_NS
      && (self.last_small_ack_ns >= since
        || (self.last_small_ack_ns > self.last_large_ack_ns
          && now_ns.saturating_sub(self.last_small_ack_ns) <= BLACKHOLE_SPAN_NS));
    let timed_out = now_ns.saturating_sub(since) >= BLACKHOLE_SPAN_NS;
    if !mixed_proven && !timed_out {
      return false;
    }
    let stamp = now_ns.min(UNSET_NS - 1);
    let failed_lo = self.lo;
    self.reset_blackhole();
    self.reset_probe();
    self.hi = self.hi.min(failed_lo);
    self.lo = MTU_MIN;
    self.lo_since_ns = stamp;
    let idx = usize::from(self.blackhole_backoff).min(BLACKHOLE_RETRY_NS_LI.len() - 1);
    self.blackhole_backoff = self.blackhole_backoff.saturating_add(1);
    self.ready_at_ns = stamp
      .saturating_add(BLACKHOLE_RETRY_NS_LI[idx])
      .min(UNSET_NS - 1);
    self.recheck_at_ns = UNSET_NS;
    true
  }

  /// Next relative timestamp (ns) this state wants a wake-up, or `None` when settled.
  #[must_use]
  pub fn next_at(&self, allow_probe: bool) -> Option<u64> {
    let probe_at = if allow_probe {
      if self.probe_size != 0 {
        (self.sent_at_ns != UNSET_NS).then(|| {
          self
            .sent_at_ns
            .saturating_add(u64::from(self.retry_span_us) * 1_000)
        })
      } else if self.ready_at_ns != UNSET_NS {
        Some(self.ready_at_ns)
      } else if self.recheck_at_ns != UNSET_NS {
        Some(self.recheck_at_ns)
      } else {
        None
      }
    } else {
      None
    };
    let bh_at = (self.lo > MTU_MIN && self.blackhole_since_ns != UNSET_NS)
      .then(|| self.blackhole_since_ns.saturating_add(BLACKHOLE_SPAN_NS));
    let confirm_at = (self.lo > MTU_MIN
      && self.large_loss_cnt >= BLACKHOLE_LOSS_THRESH
      && self.small_probe_ts_us != 0
      && self.blackhole_since_ns != UNSET_NS)
      .then(|| {
        let bh_us = ((self.blackhole_since_ns / 1_000) as u32) & 0x7FFF_FFFF;
        let delta_us = self.small_probe_ts_us.wrapping_sub(bh_us) & 0x7FFF_FFFF;
        self
          .blackhole_since_ns
          .saturating_add(u64::from(delta_us) * 1_000)
          .saturating_add(u64::from(self.retry_span_us.max(100_000)) * 1_000)
      });
    [probe_at, bh_at, confirm_at].into_iter().flatten().min()
  }

  #[inline]
  fn reset_blackhole(&mut self) {
    self.blackhole_since_ns = UNSET_NS;
    self.last_small_ack_ns = UNSET_NS;
    self.large_loss_cnt = 0;
    self.small_probe_ts_us = 0;
  }

  #[inline]
  fn reset_probe(&mut self) {
    self.probe_size = 0;
    self.token = 0;
    self.sent_at_ns = UNSET_NS;
    self.try_cnt = 0;
  }

  fn settle(&mut self, now_ns: u64, ceiling: u16) {
    self.ready_at_ns = UNSET_NS;
    if self.lo < ceiling && self.recheck_at_ns == UNSET_NS {
      self.recheck_at_ns = now_ns.saturating_add(RECHECK_SPAN_NS).min(UNSET_NS - 1);
    }
  }
}
