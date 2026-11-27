use std::time::{Duration, Instant};

use crate::config::MTU_MIN;

/// Default spacing between retries before an RTT sample is available.
const PROBE_RETRY_DEFAULT: Duration = Duration::from_millis(500);
/// Lower and upper bounds on RTT-adaptive probe retries (`3 * srtt`).
const PROBE_RETRY_MIN: Duration = Duration::from_millis(100);
const PROBE_RETRY_MAX: Duration = Duration::from_millis(1000);
/// Attempts per probe size before it is marked unusable.
const PROBE_TRY_MAX: u8 = 2;
/// Minimum search granularity; avoids wasting RTTs climbing by tiny increments.
const MIN_STEP: u16 = 16;
/// Common link MTU plateaus tested before binary bisecting (`IPv6/tunnel`, `WireGuard/IPsec`, `min IPv6`).
const PLATEAU_LI: [u16; 3] = [1452, 1380, 1280];
/// Consecutive large-only data losses (with small traffic succeeding) required for fast blackhole trigger.
const BLACKHOLE_LOSS_THRESH: u8 = 3;
/// Fallback span without any large-datagram progress before blackhole shedding fires on the clock.
const BLACKHOLE_SPAN: Duration = Duration::from_secs(2);
/// Escalating settle intervals after a blackhole fallback before probing upward again.
const BLACKHOLE_RETRY_LI: [Duration; 4] = [
  Duration::from_secs(3),
  Duration::from_secs(8),
  Duration::from_secs(15),
  Duration::from_secs(30),
];
/// Idle re-check interval once the climb settled below the ceiling.
const RECHECK_SPAN: Duration = Duration::from_secs(15);

/// `now + span`, saturating instead of panicking on an absurd span.
#[inline]
fn after(now: Instant, span: Duration) -> Instant {
  now.checked_add(span).unwrap_or(now)
}

/// Per-path RFC 8899 DPLPMTUD state machine.
///
/// The climb searches between confirmed `lo` and smallest failed `hi`:
/// the first probe jumps directly to the family/config ceiling (1 RTT on clean
/// Ethernet), failed probes walk [`PLATEAU_LI`] before bisecting down to
/// [`MIN_STEP`], and local `EMSGSIZE` notifications collapse `hi` in 0 RTT.
/// Blackhole detection tracks large (`> MTU_MIN`) vs small (`<= MTU_MIN`) data
/// packets separately so general congestion never mimics an MTU cliff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PmtudState {
  /// Largest datagram size confirmed delivered.
  lo: u16,
  /// Smallest size known to fail; `u16::MAX` while still unknown.
  hi: u16,
  /// Size of the in-flight upward probe, `0` when idle.
  probe_size: u16,
  /// Token of that probe; a stale ack never confirms a newer size.
  token: u64,
  sent_at: Option<Instant>,
  /// RTT-adaptive timeout active for the in-flight probe.
  retry_span: Duration,
  try_cnt: u8,
  /// When the current large-only loss streak began.
  blackhole_since: Option<Instant>,
  /// Last instant any data datagram larger than `MTU_MIN` was ACKed.
  last_large_ack: Instant,
  /// Last instant a small (`<= MTU_MIN`) data datagram was ACKed without any large ACK.
  last_small_ack: Option<Instant>,
  /// Count of large data losses accumulated since `blackhole_since`.
  large_loss_cnt: u8,
  /// Escalating backoff exponent for repeated blackholes on a stubborn cliff.
  blackhole_backoff: u8,
  /// Instant when the current `lo` took effect; ignores packets sent earlier.
  lo_since: Instant,
  ready_at: Option<Instant>,
  recheck_at: Option<Instant>,
}

impl PmtudState {
  /// State for a path whose current datagram budget is `base`.
  #[must_use]
  pub const fn new(base: u16, now: Instant) -> Self {
    Self {
      lo: if base < MTU_MIN { MTU_MIN } else { base },
      hi: u16::MAX,
      probe_size: 0,
      token: 0,
      sent_at: None,
      retry_span: PROBE_RETRY_DEFAULT,
      try_cnt: 0,
      blackhole_since: None,
      last_large_ack: now,
      last_small_ack: None,
      large_loss_cnt: 0,
      blackhole_backoff: 0,
      lo_since: now,
      ready_at: None,
      recheck_at: None,
    }
  }

  /// Largest datagram size confirmed delivered on this path.
  #[must_use]
  pub const fn lo(&self) -> u16 {
    self.lo
  }

  /// RTT-adaptive probe timeout: `clamp(3 * srtt, 100ms..=1000ms)` (or `500ms` before first RTT).
  #[inline]
  fn probe_retry(srtt: Duration) -> Duration {
    if srtt.is_zero() {
      PROBE_RETRY_DEFAULT
    } else {
      srtt
        .saturating_mul(3)
        .clamp(PROBE_RETRY_MIN, PROBE_RETRY_MAX)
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
  pub fn poll(&mut self, now: Instant, ceiling: u16, srtt: Duration) -> Option<u16> {
    let retry = Self::probe_retry(srtt);
    if self.probe_size != 0 {
      let retry_at = after(self.sent_at.unwrap_or(now), self.retry_span);
      if now < retry_at {
        return None;
      }
      self.try_cnt = self.try_cnt.saturating_add(1);
      if self.try_cnt < PROBE_TRY_MAX {
        self.retry_span = retry;
        return Some(self.probe_size);
      }
      let failed = self.probe_size;
      self.reset_probe();
      self.hi = self.hi.min(failed);
      self.ready_at = Some(now);
    }
    if let Some(at) = self.recheck_at
      && now >= at
    {
      // The link may have grown since the last climb; reopen the window.
      self.hi = u16::MAX;
      self.recheck_at = None;
    }
    if self.lo >= ceiling {
      self.ready_at = None;
      self.recheck_at = None;
      return None;
    }
    if self.ready_at.is_some_and(|at| now < at) {
      return None;
    }
    let Some(next) = self.next_probe_size(ceiling) else {
      self.settle(now, ceiling);
      return None;
    };
    self.probe_size = next;
    self.retry_span = retry;
    Some(next)
  }

  /// Records the emitted probe before its ack can arrive.
  pub fn on_sent(&mut self, size: u16, token: u64, now: Instant) {
    self.probe_size = size;
    self.token = token;
    self.sent_at = Some(now);
  }

  /// Drops an in-flight probe that could not be emitted, so backpressure does
  /// not consume a probe attempt.
  pub fn abort(&mut self) {
    self.reset_probe();
  }

  /// Confirms a probe ack; returns the new verified size when it grew.
  pub fn on_ack(&mut self, token: u64, now: Instant) -> Option<u16> {
    if token == 0 || token != self.token || self.probe_size == 0 {
      return None;
    }
    let size = self.probe_size;
    let prev = self.lo;
    self.reset_probe();
    self.lo = self.lo.max(size);
    if self.lo > prev {
      self.lo_since = now;
    }
    self.last_large_ack = now;
    self.reset_blackhole();
    self.blackhole_backoff = 0;
    self.ready_at = Some(now);
    self.recheck_at = None;
    (self.lo > prev).then_some(self.lo)
  }

  /// Applies a synchronous/local `EMSGSIZE` rejection to shrink `hi` in 0 RTT;
  /// returns `true` if `lo` itself had to drop below `failed_size`.
  pub fn on_emsgsize(&mut self, failed_size: u16, now: Instant) -> bool {
    if failed_size <= MTU_MIN {
      return false;
    }
    let tightened = failed_size < self.hi;
    if tightened {
      self.hi = failed_size;
      self.recheck_at = None;
      self.ready_at = Some(now);
    }
    if self.probe_size >= failed_size {
      self.reset_probe();
      self.ready_at = Some(now);
    }
    if self.lo >= failed_size {
      self.lo = MTU_MIN;
      self.lo_since = now;
      self.reset_blackhole();
      self.recheck_at = None;
      self.ready_at = Some(now);
      return true;
    }
    false
  }

  /// Updates large vs small data confirmation tracking for blackhole disambiguation.
  #[inline]
  pub fn on_data_ack(&mut self, max_size: u16, small_sent_at: Option<Instant>, now: Instant) {
    if max_size > MTU_MIN {
      self.last_large_ack = now;
      self.reset_blackhole();
      self.blackhole_backoff = 0;
    } else if let Some(sent_at) = small_sent_at
      && sent_at >= self.lo_since
    {
      self.last_small_ack = Some(now);
    }
  }

  /// Records one lost Data packet without immediately triggering blackhole
  /// collapse, so a same-batch small-packet loss cancels false suspicion first.
  pub fn record_data_loss(&mut self, size: u16, sent_at: Instant, now: Instant) {
    if self.lo <= MTU_MIN || sent_at < self.lo_since {
      return;
    }
    if size <= MTU_MIN {
      self.reset_blackhole();
      return;
    }
    match self.blackhole_since {
      None => {
        self.blackhole_since = Some(now);
        self.large_loss_cnt = 1;
      }
      Some(since) if self.last_large_ack >= since => {
        // Large datagrams still get through, so this was transient loss.
        self.blackhole_since = Some(now);
        self.large_loss_cnt = 1;
      }
      Some(_) => {
        self.large_loss_cnt = self.large_loss_cnt.saturating_add(1);
      }
    }
  }

  /// Evaluates both the fast mixed-traffic trigger (`>= 3` large losses while
  /// small packets are still ACKed) and the 2s clock-driven bulk-traffic fallback.
  pub fn poll_blackhole(&mut self, now: Instant) -> bool {
    if self.lo <= MTU_MIN {
      self.reset_blackhole();
      return false;
    }
    let Some(since) = self.blackhole_since else {
      return false;
    };
    if self.last_large_ack >= since {
      self.reset_blackhole();
      return false;
    }
    let mixed_proven = self.large_loss_cnt >= BLACKHOLE_LOSS_THRESH
      && self.last_small_ack.is_some_and(|t| {
        t >= since
          || (t > self.last_large_ack && now.saturating_duration_since(t) <= BLACKHOLE_SPAN)
      });
    let timed_out = now.saturating_duration_since(since) >= BLACKHOLE_SPAN;
    if !mixed_proven && !timed_out {
      return false;
    }
    let failed_lo = self.lo;
    self.reset_blackhole();
    self.reset_probe();
    self.hi = self.hi.min(failed_lo);
    self.lo = MTU_MIN;
    self.lo_since = now;
    let idx = usize::from(self.blackhole_backoff).min(BLACKHOLE_RETRY_LI.len() - 1);
    self.blackhole_backoff = self.blackhole_backoff.saturating_add(1);
    self.ready_at = Some(after(now, BLACKHOLE_RETRY_LI[idx]));
    self.recheck_at = None;
    true
  }

  /// Next instant this state wants a wake-up, or `None` when settled.
  #[must_use]
  pub fn next_at(&self, allow_probe: bool) -> Option<Instant> {
    let probe_at = if allow_probe {
      if self.probe_size != 0 {
        self.sent_at.map(|at| after(at, self.retry_span))
      } else {
        self.ready_at.or(self.recheck_at)
      }
    } else {
      None
    };
    let bh_at = (self.lo > MTU_MIN)
      .then_some(self.blackhole_since)
      .flatten()
      .map(|since| after(since, BLACKHOLE_SPAN));
    match (probe_at, bh_at) {
      (Some(a), Some(b)) => Some(a.min(b)),
      (Some(a), None) | (None, Some(a)) => Some(a),
      (None, None) => None,
    }
  }

  #[inline]
  fn reset_blackhole(&mut self) {
    self.blackhole_since = None;
    self.last_small_ack = None;
    self.large_loss_cnt = 0;
  }

  #[inline]
  fn reset_probe(&mut self) {
    self.probe_size = 0;
    self.token = 0;
    self.sent_at = None;
    self.try_cnt = 0;
  }

  fn settle(&mut self, now: Instant, ceiling: u16) {
    self.ready_at = None;
    if self.lo < ceiling && self.recheck_at.is_none() {
      self.recheck_at = Some(after(now, RECHECK_SPAN));
    }
  }
}
