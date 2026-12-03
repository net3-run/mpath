mod loss;

use std::time::{Duration, Instant};

use crate::{
  config::{CongestionConfig, HighspeedTuning, MSS_BYTE},
  decision::SendDecision,
  mode::CongestionMode,
  num::{mul_div, mul_div_ns},
  snapshot::CongestionSnapshot,
  state::CongestionState,
  time::micro,
};

/// Anything larger than an hour is not a usable path RTT and would overflow
/// deadline arithmetic after decoding from the wire.
const MAX_RTT: Duration = Duration::from_secs(3_600);
const DEFAULT_MAX_ACK_DELAY_US: u64 = 25_000;
const CAP_MAX_ACK_DELAY_US: u64 = 50_000;
const MIN_VAR_US: u64 = 1_000;
const NANO_PER_SEC: u64 = 1_000_000_000;
/// Fixed-point shift for the precomputed `ns_per_byte` reciprocal.
const RECIP_SHIFT: u32 = 32;
/// `1e9 * 2^32`, the reciprocal numerator; fits `u64` for every rate >= 1.
const RECIP_NUM: u64 = NANO_PER_SEC << RECIP_SHIFT;

/// Sentinel timestamp placing initial EDT well before `base` so the bucket starts full.
const EDT_UNTOUCHED: i64 = i64::MIN / 2;

/// Whole nanoseconds of `value`, saturating beyond the `u64` range.
#[inline]
fn nano(value: Duration) -> u64 {
  u64::try_from(value.as_nanos()).unwrap_or(u64::MAX)
}

/// State that survives a mode switch. Every algorithm owns one; switching
/// copies it into the new controller instead of rebuilding it.
#[derive(Clone, Copy, Debug)]
pub struct CoreState {
  pub cfg: CongestionConfig,
  pub cwnd: u64,
  pub ssthresh: u64,
  pub srtt: Duration,
  pub rttvar: Duration,
  pub min_rtt: Option<Duration>,
  pub inflight: u64,
  pub(crate) pacing_rate: u64,
  pub state: CongestionState,
  pub loss_ppm: u32,
  pub ack_delay: Duration,
  /// Highspeed tuning knobs; other modes only carry them across a switch.
  pub tuning: HighspeedTuning,
  base: Instant,
  sample_cnt: u32,
  loss_win_start_ns: u64,
  win_acked: u64,
  win_lost: u64,
  prev_win_acked: u64,
  last_win_loss_ppm: u32,
  last_win_total: u64,
  ewma_loss_ppm: u32,
  /// Earliest Departure Time (nanoseconds relative to `base`) for truncation-free pacing.
  next_send_ns: i64,
  /// Mode-specific ceiling on top of `cfg.burst_byte_max`.
  burst_cap: u32,
  /// `floor(1e9 * 2^32 / pacing_rate)`, zero while unpaced.
  ///
  /// Paced byte-to-time conversion becomes a multiply-and-shift, so the
  /// per-packet send path has no variable-divisor division.
  ns_per_byte_q32: u64,
}

impl CoreState {
  pub fn new(cfg: CongestionConfig, now: Instant, state: CongestionState) -> Self {
    let cfg = cfg.sanitized();
    let min = cfg.min_cwnd.max(1);
    let max = cfg.max_cwnd.max(min);
    let burst_cap = cfg.burst_byte_max;
    Self {
      cfg,
      cwnd: cfg.initial_cwnd.clamp(min, max),
      ssthresh: u64::MAX,
      srtt: Duration::ZERO,
      rttvar: Duration::ZERO,
      min_rtt: None,
      inflight: 0,
      pacing_rate: 0,
      state,
      loss_ppm: 0,
      ack_delay: Duration::ZERO,
      tuning: cfg.tuning,
      base: now,
      sample_cnt: 0,
      loss_win_start_ns: 0,
      win_acked: 0,
      win_lost: 0,
      prev_win_acked: 0,
      last_win_loss_ppm: 0,
      last_win_total: 0,
      ewma_loss_ppm: 0,
      next_send_ns: EDT_UNTOUCHED,
      burst_cap,
      ns_per_byte_q32: 0,
    }
  }

  #[must_use]
  #[inline]
  pub const fn pacing_rate(&self) -> u64 {
    self.pacing_rate
  }

  /// Sets the pacing rate and refreshes the fixed-point reciprocal.
  #[inline]
  pub fn set_pacing_rate(&mut self, rate: u64) {
    self.pacing_rate = rate;
    self.ns_per_byte_q32 = RECIP_NUM.checked_div(rate).unwrap_or(0);
  }

  /// Nanoseconds needed to drain `byte` at the current pacing rate.
  #[inline]
  fn byte_to_ns(&self, byte: u64) -> u64 {
    if self.ns_per_byte_q32 == 0 {
      return 0;
    }
    let ns = (u128::from(byte) * u128::from(self.ns_per_byte_q32)) >> RECIP_SHIFT;
    u64::try_from(ns).unwrap_or(u64::MAX)
  }

  #[inline]
  pub(crate) fn rel_ns(&self, now: Instant) -> u64 {
    nano(now.saturating_duration_since(self.base))
  }

  #[inline]
  pub(crate) fn rel_us(&self, now: Instant) -> u64 {
    micro(now.saturating_duration_since(self.base))
  }

  #[inline]
  fn rel_ns_i64(&self, now: Instant) -> i64 {
    i64::try_from(self.rel_ns(now)).unwrap_or(i64::MAX)
  }

  /// Tightens the burst ceiling for the current mode without exceeding `cfg.burst_byte_max`.
  #[inline]
  pub fn set_burst_cap(&mut self, cap: u32) {
    self.burst_cap = cap.min(self.cfg.burst_byte_max);
  }

  /// Storage capacity of the pacing window, scaled smoothly to 2 ms at
  /// `pacing_rate` (floored at 4 MSS for GSO efficiency) so shallow ISP buckets
  /// are never slammed by full `DEFAULT_BURST_BYTE_MAX` cold bursts.
  #[must_use]
  #[inline]
  pub fn bucket_cap(&self) -> u64 {
    let hard = u64::from(self.burst_cap.min(self.cfg.burst_byte_max));
    if self.pacing_rate == 0 {
      return hard;
    }
    let floor = if self.pacing_rate < 150_000 {
      2 * MSS_BYTE
    } else {
      4 * MSS_BYTE
    };
    let paced_2ms = (self.pacing_rate / 500).max(floor);
    hard.min(paced_2ms)
  }

  #[inline]
  fn burst_ns(&self, cap: u64) -> u64 {
    if self.pacing_rate == 0 {
      0
    } else {
      self.byte_to_ns(cap)
    }
  }

  /// Advances EDT for a send stamped at `now` and accounts `byte` in flight.
  #[inline]
  pub fn on_sent_at(&mut self, byte: u64, now: Instant) {
    self.advance_edt(byte, now);
    self.inflight = self.inflight.saturating_add(byte);
  }

  /// Accounts non-ack-eliciting overhead (FEC parity, probes) against pacing
  /// debt without adding it to `inflight`: those bytes never enter the flight
  /// table, so counting them as in-flight would permanently shrink the window.
  #[inline]
  pub fn on_overhead_at(&mut self, byte: u64, now: Instant) {
    self.advance_edt(byte, now);
  }

  #[inline]
  fn advance_edt(&mut self, byte: u64, now: Instant) {
    if self.pacing_rate > 0 {
      let cap = self.bucket_cap();
      let now_ns = self.rel_ns_i64(now);
      let burst_ns = i64::try_from(self.burst_ns(cap)).unwrap_or(i64::MAX);
      let floor_ns = now_ns.saturating_sub(burst_ns);
      let send_ns = i64::try_from(self.byte_to_ns(byte)).unwrap_or(i64::MAX);
      // Keep real departure debt instead of truncating it at `now`: a burst
      // that exceeds the bucket must slow the next packets down, otherwise the
      // wire rate pierces `pacing_rate` and a policer drops micro-bursts. The
      // upper bound only catches pathological bursts that exceed two buckets.
      let next = self.next_send_ns.max(floor_ns).saturating_add(send_ns);
      let ceiling = now_ns.saturating_add(burst_ns.saturating_mul(2));
      self.next_send_ns = next.min(ceiling);
    }
  }

  /// Advances EDT without a timestamp; excess idle credit decays lazily at the next read.
  #[inline]
  pub fn on_sent(&mut self, byte: u64) {
    if self.pacing_rate > 0 {
      let send_ns = i64::try_from(self.byte_to_ns(byte)).unwrap_or(i64::MAX);
      self.next_send_ns = self.next_send_ns.saturating_add(send_ns);
    }
    self.inflight = self.inflight.saturating_add(byte);
  }

  /// Resets pacing credit to a fresh burst after an idle restart or timeout.
  #[inline]
  pub fn restart_pacing(&mut self, now: Instant) {
    if self.pacing_rate == 0 {
      self.next_send_ns = EDT_UNTOUCHED;
      return;
    }
    let cap = self.bucket_cap();
    let burst_ns = i64::try_from(self.burst_ns(cap)).unwrap_or(i64::MAX);
    self.next_send_ns = self.rel_ns_i64(now).saturating_sub(burst_ns);
  }

  #[must_use]
  #[inline]
  pub fn min_rtt(&self) -> Duration {
    self.min_rtt.unwrap_or(Duration::ZERO)
  }

  /// RFC 6298 smoothing plus a running minimum. Returns whether the minimum
  /// was improved by this sample.
  #[inline]
  pub fn note_rtt(&mut self, rtt: Duration) -> bool {
    if rtt.is_zero() {
      return false;
    }
    let rtt = rtt.min(MAX_RTT);
    let rtt_us = micro(rtt);
    if self.sample_cnt == 0 {
      self.srtt = rtt;
      self.rttvar = Duration::from_micros(rtt_us / 2);
    } else {
      let srtt_us = micro(self.srtt);
      let delta = srtt_us.abs_diff(rtt_us);
      let var_us = micro(self.rttvar).saturating_mul(3).saturating_add(delta) / 4;
      self.rttvar = Duration::from_micros(var_us);
      let next = srtt_us.saturating_mul(7).saturating_add(rtt_us) / 8;
      self.srtt = Duration::from_micros(next);
    }
    let (improved, next) = match self.min_rtt {
      Some(old) => (rtt < old, old.min(rtt)),
      None => (true, rtt),
    };
    self.min_rtt = Some(next);
    self.sample_cnt = self.sample_cnt.saturating_add(1);
    improved
  }

  /// RFC 9002 Probe Timeout (`srtt + max(4 * rttvar, 1ms) + max_ack_delay`).
  #[must_use]
  #[inline]
  pub fn pto(&self) -> Duration {
    if self.sample_cnt == 0 {
      return Duration::from_secs(1);
    }
    let srtt = micro(self.srtt);
    let var = micro(self.rttvar).saturating_mul(4).max(MIN_VAR_US);
    let ack_delay = micro(self.ack_delay).clamp(DEFAULT_MAX_ACK_DELAY_US, CAP_MAX_ACK_DELAY_US);
    Duration::from_micros(srtt.saturating_add(var).saturating_add(ack_delay))
  }

  #[inline]
  pub fn clamp_cwnd(&mut self) {
    let min = self.cfg.min_cwnd.max(1);
    let max = self.cfg.max_cwnd.max(min);
    self.cwnd = self.cwnd.clamp(min, max);
  }

  /// Bytes sendable right now: EDT burst budget capped by flight room and `bucket_cap`.
  #[must_use]
  #[inline]
  pub fn burst_byte_max(&self, now: Instant) -> u64 {
    let cap = self.bucket_cap();
    let available = self.token_available(now, cap);
    let room = self.cwnd.saturating_sub(self.inflight);
    available.min(room).min(cap)
  }

  /// Time until the EDT pacer releases at least `byte` bytes (capped at
  /// `bucket_cap()`), independent of cwnd room; `Duration::ZERO` when ready.
  #[must_use]
  #[inline]
  pub fn pacing_wait_for(&self, byte: u64, now: Instant) -> Duration {
    if self.pacing_rate == 0 || byte == 0 {
      return Duration::ZERO;
    }
    let cap = self.bucket_cap();
    let want = byte.min(cap);
    let now_ns = self.rel_ns_i64(now);
    let want_ns = i64::try_from(self.byte_to_ns(want)).unwrap_or(i64::MAX);
    let target_ns = self.next_send_ns.saturating_add(want_ns);
    if now_ns >= target_ns {
      Duration::ZERO
    } else {
      Duration::from_nanos(u64::try_from(target_ns - now_ns).unwrap_or(u64::MAX).max(1))
    }
  }

  /// Available burst bytes at `now` derived from EDT departure debt/credit.
  #[must_use]
  #[inline]
  fn token_available(&self, now: Instant, cap: u64) -> u64 {
    if self.pacing_rate == 0 {
      return cap;
    }
    let now_ns = self.rel_ns_i64(now);
    let diff = i128::from(now_ns) - i128::from(self.next_send_ns);
    if diff <= 0 {
      return 0;
    }
    let burst_ns = self.burst_ns(cap);
    let credit_ns = u64::try_from(diff).unwrap_or(u64::MAX);
    if credit_ns >= burst_ns {
      cap
    } else {
      mul_div_ns(self.pacing_rate, credit_ns).min(cap)
    }
  }

  /// Bytes that fit in flight at `rate` for one minimum RTT.
  #[must_use]
  #[inline]
  pub fn bdp_byte(&self, rate: u64) -> u64 {
    self
      .min_rtt
      .map_or(0, |rtt| mul_div(rate, micro(rtt), 1_000_000))
  }

  /// Recomputes pacing from the congestion window and the smoothed RTT.
  #[inline]
  pub fn pace_from_cwnd(&mut self, gain_ppm: u32) {
    let srtt_us = micro(self.srtt);
    if srtt_us == 0 {
      return;
    }
    self.set_pacing_rate(mul_div(self.cwnd, u64::from(gain_ppm), srtt_us).max(1));
  }

  #[must_use]
  #[inline]
  pub fn rtt_prop(&self) -> Duration {
    self.srtt.saturating_sub(self.min_rtt())
  }

  /// Path queueing delay.
  ///
  /// `AckSample::rtt` already excludes receiver ACK dwell, so `srtt - min_rtt`
  /// is pure queueing delay; subtracting `ack_delay` again would bias every
  /// loss/queue classification by the peer's delayed-ACK interval.
  #[must_use]
  #[inline]
  pub fn queue_delay(&self) -> Duration {
    self.rtt_prop()
  }

  #[must_use]
  pub fn decision(&self, now: Instant) -> SendDecision {
    let can_send = self.inflight < self.cwnd;
    let cap = self.bucket_cap();
    let room = self.cwnd.saturating_sub(self.inflight);
    let burst = self.token_available(now, cap).min(room).min(cap);
    let burst_byte_max = u32::try_from(burst).unwrap_or(u32::MAX);
    let pacing_delay = if burst > 0 || self.pacing_rate == 0 {
      Duration::ZERO
    } else {
      let need = room.min(cap.min(MSS_BYTE)).max(1);
      let wait = self.pacing_wait_for(need, now);
      if can_send && wait.is_zero() {
        Duration::from_nanos(1)
      } else {
        wait
      }
    };
    SendDecision {
      can_send,
      pacing_delay,
      cwnd: self.cwnd,
      inflight: self.inflight,
      burst_byte_max,
    }
  }

  #[must_use]
  pub fn snapshot(&self, mode: CongestionMode, queue_delay: Duration) -> CongestionSnapshot {
    CongestionSnapshot {
      mode,
      cwnd: self.cwnd,
      ssthresh: self.ssthresh,
      srtt: self.srtt,
      min_rtt: self.min_rtt(),
      inflight: self.inflight,
      pacing_rate: self.pacing_rate,
      queue_delay,
      loss_ppm: self.loss_ppm,
      state: self.state,
    }
  }
}
