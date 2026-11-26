use std::time::{Duration, Instant};

use mpath_cc::{MSS_BYTE, micro, mul_div};

/// Max bandwidth filter depth, in delivery samples.
pub(crate) const BW_WIN: usize = 10;
/// Minimum duration represented by one `bw_ring` slot so the `BW_WIN`-slot
/// max-bandwidth filter spans at least one `PROBE_WAIT` cycle (`2.5s > 2.0s`).
pub(crate) const BW_SLOT_SPAN_MIN: Duration = Duration::from_millis(250);
/// Minimum delivery-rate sampling window, suppressing ACK-compression spikes.
pub(crate) const BW_SAMPLE_MIN_FLOOR: Duration = Duration::from_millis(10);
pub(crate) const BW_SAMPLE_MIN_CEIL: Duration = Duration::from_millis(20);
/// Startup exits once bandwidth stalls for this many rounds (BBRv3 `full_bw_cnt`).
pub(crate) const FULL_BW_STEP_MAX: u8 = 3;
/// Minimum delivery bytes before evaluating a stateless policer cliff (32 MSS).
pub(crate) const LT_MIN_BYTE: u64 = 32 * MSS_BYTE;
/// Live loss floor indicating a stateless UDP policer cliff (15%).
pub(crate) const LT_CLIFF_LOSS_PPM: u32 = 150_000;
/// Prior baseline loss ceiling for separating clean policers from random WAN loss (4%).
pub(crate) const LT_CLEAN_BASE_MAX_PPM: u32 = 40_000;
/// Minimum positive jump over prior baseline loss separating policer cliffs from steady WAN loss (12%).
pub(crate) const LT_CLIFF_DELTA_PPM: u32 = 120_000;
/// Grazing-ramp policer bounds (20%/32%/16%) for finely paced Startup flows crossing a stateless UDP policer.
pub(crate) const LT_RAMP_BASE_MAX_PPM: u32 = 200_000;
pub(crate) const LT_RAMP_CLIFF_PPM: u32 = 320_000;
pub(crate) const LT_RAMP_DELTA_PPM: u32 = 160_000;
/// Minimum settle window discarding pre-lock/pre-refinement in-flight drops.
pub(crate) const LT_SETTLE_FLOOR: Duration = Duration::from_millis(30);
/// Conservative safety multiplier on measured sustained delivery rate (0.95x).
pub(crate) const LT_BW_SAFETY_NUM: u64 = 95;
pub(crate) const LT_BW_SAFETY_DEN: u64 = 100;
/// Remaining loss above 6% triggers one single-step policer rate refinement.
pub(crate) const LT_REFINE_LOSS_PPM: u32 = 60_000;
/// Residual loss above 12% after refinement proves random WAN loss rather than policer.
pub(crate) const LT_VERIFY_FAIL_PPM: u32 = 120_000;
/// Hold locked policer pacing at least 16 rounds and 3s before probing upward again.
pub(crate) const LT_LOCK_MIN_ROUNDS: u8 = 16;
pub(crate) const LT_LOCK_MIN_SPAN: Duration = Duration::from_secs(3);
/// Cooldown after a false-positive random-loss unlock before `lt_bw` may re-engage.
pub(crate) const LT_COOLDOWN_SPAN: Duration = Duration::from_secs(4);
/// Rolling bound for sustained policer delivery rate sampling.
pub(crate) const LT_SAMPLE_SPAN_FLOOR: Duration = Duration::from_millis(30);
/// Sliding half-window bounds for sustained policer delivery sampling.
pub(crate) const LT_HALF_SPAN_FLOOR: Duration = Duration::from_millis(20);
pub(crate) const LT_HALF_SPAN_CEIL: Duration = Duration::from_millis(50);
/// Minimum live interval and delivered bytes before computing in-progress policer delivery rate.
pub(crate) const LT_LIVE_SPAN_FLOOR: Duration = Duration::from_millis(20);
pub(crate) const LT_LIVE_MIN_BYTE: u64 = 16 * MSS_BYTE;
/// Loss floor that exits Startup early when persistent queueing buildup is also observed (5%).
pub(crate) const STARTUP_QUEUE_LOSS_PPM: u32 = 50_000;
/// Startup needs 25% round-over-round growth to count as progress.
const FULL_BW_GROWTH_NUM: u64 = 5;
const FULL_BW_GROWTH_DEN: u64 = 4;
/// `min_rtt` window and ProbeRtt trigger: 10 seconds.
pub(crate) const MIN_RTT_WINDOW: Duration = Duration::from_secs(10);
/// ProbeRtt holds the floor window for this long.
pub(crate) const PROBE_RTT_SPAN: Duration = Duration::from_millis(200);
/// Wall-clock wait between ProbeBW bandwidth probes.
pub(crate) const PROBE_WAIT: Duration = Duration::from_secs(2);
/// An Up phase longer than this many min RTTs always falls back to Down.
pub(crate) const UP_SPAN_MAX: u32 = 4;
/// Drain paces at half the model rate to empty the startup queue.
pub(crate) const DRAIN_GAIN_PPM: u32 = 500_000;
/// Cruise and Refill pace at the model rate.
pub(crate) const CRUISE_GAIN_PPM: u32 = 1_000_000;
/// A delivery gap larger than this is idle, not a rate sample.
pub(crate) const IDLE_INTERVAL: Duration = Duration::from_secs(1);
/// Cap on the `inflight_hi` slope doubling exponent (BBRv3 `bw_probe_up_rounds`).
pub(crate) const PROBE_UP_STEP_CAP: u8 = 30;
/// ExtraAcked max-filter depth, in RTT rounds.
const EXTRA_ACKED_WIN: usize = 8;
/// Vivace queueing-delay floor before gradient backoff triggers.
pub(crate) const VIVACE_QUEUE_FLOOR: Duration = Duration::from_millis(25);
/// Vivace queue gradient threshold over one round (20% of min_rtt = 200,000 ppm).
pub(crate) const VIVACE_GRAD_THRESH_PPM: i32 = 200_000;
/// STORM loss-slope jump threshold over one round (15% jump = 150,000 ppm).
pub(crate) const STORM_LOSS_DELTA_PPM: i32 = 150_000;
/// LADR repeat-retransmission threshold within one round (`>=2`-retrans events).
pub(crate) const LADR_REPEAT_THRESH: u32 = 4;
/// LADR loss floor before repeat retransmissions back down rate (10%).
pub(crate) const LADR_REPEAT_LOSS_MIN_PPM: u32 = 100_000;
/// Gentle multiplicative trim factor for LADR/Vivace (0.90x).
pub(crate) const LADR_TRIM_PPM: u64 = 900_000;

/// Startup growth check: `bw` gained at least 25% over `full_bw`.
#[inline]
pub(crate) fn bw_grew(full_bw: u64, bw: u64) -> bool {
  full_bw == 0 || bw >= mul_div(full_bw, FULL_BW_GROWTH_NUM, FULL_BW_GROWTH_DEN)
}

/// Internal BBRv3-style phase, mapped onto the public `CongestionState`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HsPhase {
  Startup,
  Drain,
  ProbeBwDown,
  ProbeBwCruise,
  ProbeBwRefill,
  ProbeBwUp,
  ProbeRtt,
}

/// Windowed maximum of ACK aggregation overshoot.
///
/// Delayed or bunched ACKs deliver bursts well above `bw * interval`; without
/// compensation the BDP window would choke during every inter-ACK silence.
/// The overshoot is tracked per interval, folded into a per-round max, and
/// the filter keeps the maximum across the recent rounds.
#[derive(Clone, Debug)]
pub(crate) struct ExtraAcked {
  round_ring: [u64; EXTRA_ACKED_WIN],
  pos: usize,
  interval_start: Option<Instant>,
  interval_byte: u64,
}

impl ExtraAcked {
  pub(crate) const fn new() -> Self {
    Self {
      round_ring: [0; EXTRA_ACKED_WIN],
      pos: 0,
      interval_start: None,
      interval_byte: 0,
    }
  }

  /// Drop every per-round maximum (mode switch, timeout, probe restart).
  pub(crate) fn reset(&mut self) {
    self.round_ring = [0; EXTRA_ACKED_WIN];
    self.pos = 0;
    self.interval_byte = 0;
    self.interval_start = None;
  }

  /// Fold one ACK into the filter. `bw` is the model bandwidth and `cwnd`
  /// bounds a single overshoot, mirroring the BBR aggregation budget.
  pub(crate) fn update(
    &mut self,
    now: Instant,
    acked_byte: u32,
    bw: u64,
    cwnd: u64,
    round_start: bool,
    app_limited: bool,
  ) {
    if round_start {
      self.pos = (self.pos + 1) % EXTRA_ACKED_WIN;
      self.round_ring[self.pos] = 0;
    }
    if app_limited {
      // Idle or app-limited traffic says nothing about aggregation; reopen
      // the interval so silence is never billed as overshoot.
      self.interval_byte = 0;
      self.interval_start = None;
      return;
    }
    let interval = self
      .interval_start
      .map_or(Duration::ZERO, |at| now.saturating_duration_since(at));
    let mut expected = mul_div(bw, micro(interval), 1_000_000);
    if self.interval_byte <= expected {
      // ACK rate below the model rate: restart the interval and credit this
      // ACK in full, exactly as a bunched delivery deserves.
      self.interval_byte = 0;
      self.interval_start = Some(now);
      expected = 0;
    }
    self.interval_byte = self.interval_byte.saturating_add(u64::from(acked_byte));
    let extra = self.interval_byte.saturating_sub(expected).min(cwnd);
    let slot = &mut self.round_ring[self.pos];
    *slot = (*slot).max(extra);
  }

  /// Maximum overshoot across the recent RTT rounds.
  #[must_use]
  pub(crate) fn value(&self) -> u64 {
    self.round_ring.iter().copied().max().unwrap_or(0)
  }
}
