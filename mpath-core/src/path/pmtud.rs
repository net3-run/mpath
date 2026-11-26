use std::time::{Duration, Instant};

use crate::config::MTU_MIN;

/// Spacing between retries of one probe size.
const PROBE_RETRY: Duration = Duration::from_millis(500);
/// Attempts per probe size before it is marked unusable.
const PROBE_TRY_MAX: u8 = 3;
/// Settle time after a blackhole fallback before probing upward again.
const BLACKHOLE_RETRY: Duration = Duration::from_secs(2);
/// Span without a single delivered data datagram before a path is treated as
/// blackholed. Policer and random loss always let some datagrams through inside
/// this window, so only a real MTU cliff sheds the path.
const BLACKHOLE_SPAN: Duration = Duration::from_secs(2);
/// Idle re-check interval once the climb settled below the ceiling.
const RECHECK_SPAN: Duration = Duration::from_secs(15);
/// Datagram-size tolerance when deciding a packet counts as full size.
pub(crate) const FULL_SIZE_SLACK: u16 = 64;

/// `now + span`, saturating instead of panicking on an absurd span.
#[inline]
fn after(now: Instant, span: Duration) -> Instant {
  now.checked_add(span).unwrap_or(now)
}

/// Per-path path-MTU discovery state.
///
/// The climb is a binary search between the largest verified datagram
/// [`Self::lo`] and the smallest rejected one [`Self::hi`]: the first probe
/// jumps straight to the ceiling (one round trip on a clean link), and every
/// rejection halves the remaining window. A blackhole (full-size losses with no
/// data delivery at all for two seconds) resets the search from [`MTU_MIN`], so
/// an overlay link that shrank from a physical 1452 to a 1280 tunnel keeps
/// carrying traffic at 1200 and still re-learns any later growth.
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
  try_cnt: u8,
  /// When the current full-size loss streak began.
  blackhole_since: Option<Instant>,
  /// Last instant any data datagram was delivered on this path.
  last_delivery: Instant,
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
      try_cnt: 0,
      blackhole_since: None,
      last_delivery: now,
      ready_at: None,
      recheck_at: None,
    }
  }

  /// Largest datagram size confirmed delivered on this path.
  #[must_use]
  pub const fn lo(&self) -> u16 {
    self.lo
  }

  /// Next probe size the caller should emit now, if any.
  #[must_use]
  pub fn poll(&mut self, now: Instant, ceiling: u16) -> Option<u16> {
    if self.probe_size != 0 {
      let retry_at = after(self.sent_at.unwrap_or(now), PROBE_RETRY);
      if now < retry_at {
        return None;
      }
      self.try_cnt = self.try_cnt.saturating_add(1);
      if self.try_cnt < PROBE_TRY_MAX {
        return Some(self.probe_size);
      }
      let failed = self.probe_size;
      self.reset_probe();
      self.hi = self.hi.min(failed);
      self.ready_at = Some(after(now, PROBE_RETRY));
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
    let next = if self.hi == u16::MAX {
      ceiling
    } else {
      self.lo.saturating_add(self.hi.saturating_sub(self.lo) / 2)
    };
    if next <= self.lo {
      self.settle(now, ceiling);
      return None;
    }
    self.probe_size = next;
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
    self.on_progress(now);
    self.ready_at = Some(now);
    self.recheck_at = None;
    (self.lo > prev).then_some(self.lo)
  }

  /// Clears the blackhole streak after any data datagram was delivered.
  #[inline]
  pub fn on_progress(&mut self, now: Instant) {
    self.last_delivery = now;
    self.blackhole_since = None;
  }

  /// Records one full-size loss event and evaluates the blackhole streak.
  pub fn on_blackhole(&mut self, now: Instant, ceiling: u16) -> bool {
    if self.lo <= MTU_MIN {
      // Already at the overlay floor: nothing larger can be in flight.
      self.blackhole_since = None;
      return false;
    }
    match self.blackhole_since {
      None => self.blackhole_since = Some(now),
      Some(since) if self.last_delivery >= since => {
        // Something still gets through, so this is random or policer loss.
        self.blackhole_since = Some(now);
      }
      Some(_) => {}
    }
    self.poll_blackhole(now, ceiling)
  }

  /// Time-driven half of the blackhole check.
  ///
  /// A real MTU cliff silences the path (every large datagram is dropped), so
  /// the fallback must fire on the clock even when no further loss events are
  /// reported. A blackhole at the verified size proves the link changed, not
  /// that this exact size is permanently unusable, so a fallback from the
  /// ceiling reopens the whole window and retries the ceiling first.
  pub fn poll_blackhole(&mut self, now: Instant, ceiling: u16) -> bool {
    if self.lo <= MTU_MIN {
      self.blackhole_since = None;
      return false;
    }
    let Some(since) = self.blackhole_since else {
      return false;
    };
    if self.last_delivery >= since || now.saturating_duration_since(since) < BLACKHOLE_SPAN {
      return false;
    }
    self.blackhole_since = None;
    let failed = self.lo;
    self.reset_probe();
    self.hi = if failed >= ceiling { u16::MAX } else { failed };
    self.lo = MTU_MIN;
    self.ready_at = Some(after(now, BLACKHOLE_RETRY));
    self.recheck_at = None;
    true
  }

  /// Next instant this state wants a wake-up, or `None` when settled.
  #[must_use]
  pub fn next_at(&self) -> Option<Instant> {
    if self.probe_size != 0 {
      self.sent_at.map(|at| after(at, PROBE_RETRY))
    } else {
      self.ready_at.or(self.recheck_at)
    }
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
    if self.lo < ceiling {
      self.recheck_at = Some(after(now, RECHECK_SPAN));
    }
  }
}
