mod loss;

use std::time::{Duration, Instant};

use crate::{
  config::{CongestionConfig, HighspeedTuning, MSS_BYTE},
  decision::SendDecision,
  mode::CongestionMode,
  num::mul_div,
  snapshot::CongestionSnapshot,
  state::CongestionState,
  time::micro,
};

/// Anything larger than an hour is not a usable path RTT and would overflow
/// deadline arithmetic after decoding from the wire.
const MAX_RTT: Duration = Duration::from_secs(3_600);
const MIN_PTO: Duration = Duration::from_millis(2);
const NANO_PER_SEC: u64 = 1_000_000_000;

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
  pub pacing_rate: u64,
  pub state: CongestionState,
  pub loss_ppm: u32,
  pub ack_delay: Duration,
  /// Highspeed tuning knobs; other modes only carry them across a switch.
  pub tuning: HighspeedTuning,
  sample_cnt: u32,
  loss_win_start: Instant,
  win_acked: u64,
  win_lost: u64,
  prev_win_acked: u64,
  last_win_loss_ppm: u32,
  last_win_total: u64,
  ewma_loss_ppm: u32,
  /// Token bucket level in bytes, refilled lazily at `pacing_rate`.
  token_byte: u64,
  token_stamp: Instant,
  /// Mode-specific ceiling on top of `cfg.burst_byte_max`.
  burst_cap: u32,
}

impl CoreState {
  pub fn new(cfg: CongestionConfig, now: Instant, state: CongestionState) -> Self {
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
      sample_cnt: 0,
      loss_win_start: now,
      win_acked: 0,
      win_lost: 0,
      prev_win_acked: 0,
      last_win_loss_ppm: 0,
      last_win_total: 0,
      ewma_loss_ppm: 0,
      token_byte: u64::from(burst_cap),
      token_stamp: now,
      burst_cap,
    }
  }

  /// Tighten the burst ceiling for the current mode without exceeding the
  /// configured cap.
  #[inline]
  pub fn set_burst_cap(&mut self, cap: u32) {
    self.burst_cap = cap.min(self.cfg.burst_byte_max);
    self.token_byte = self.token_byte.min(u64::from(self.burst_cap));
  }

  /// Storage capacity of the pacing token bucket, scaled smoothly to 2 ms at
  /// `pacing_rate` (floored at 4 MSS for GSO efficiency) so shallow ISP buckets
  /// are never slammed by full 32 KiB cold bursts.
  #[must_use]
  #[inline]
  pub fn bucket_cap(&self) -> u64 {
    let hard = u64::from(self.burst_cap.min(self.cfg.burst_byte_max));
    if self.pacing_rate == 0 {
      return hard;
    }
    let paced_2ms = (self.pacing_rate / 500).max(4 * MSS_BYTE);
    hard.min(paced_2ms)
  }

  /// Refill the bucket for a send stamped at `now`, then consume `byte`.
  #[inline]
  pub fn on_sent_at(&mut self, byte: u64, now: Instant) {
    let cap = self.bucket_cap();
    self.token_byte = self.token_available(now, cap).saturating_sub(byte);
    self.token_stamp = now;
    self.inflight = self.inflight.saturating_add(byte);
  }

  /// Consume flight without a timestamp; the bucket refills lazily in
  /// [`Self::decision`] against the previous stamp.
  #[inline]
  pub fn on_sent(&mut self, byte: u64) {
    self.token_byte = self.token_byte.saturating_sub(byte);
    self.inflight = self.inflight.saturating_add(byte);
  }

  /// Fresh bucket after an idle restart or timeout.
  #[inline]
  pub fn restart_pacing(&mut self, now: Instant) {
    self.token_byte = self.bucket_cap();
    self.token_stamp = now;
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

  /// Retransmission timeout estimate from the smoothed RTT and its variance.
  #[must_use]
  #[inline]
  pub fn pto(&self) -> Duration {
    if self.sample_cnt == 0 {
      return Duration::from_secs(1);
    }
    let srtt = micro(self.srtt);
    let span = srtt
      .saturating_add(micro(self.rttvar).saturating_mul(4))
      .saturating_add(srtt.saturating_mul(2).max(micro(MIN_PTO)));
    Duration::from_micros(span)
  }

  #[inline]
  pub fn clamp_cwnd(&mut self) {
    let min = self.cfg.min_cwnd.max(1);
    let max = self.cfg.max_cwnd.max(min);
    self.cwnd = self.cwnd.clamp(min, max);
  }

  /// Bytes sendable right now: bucket level capped by flight room and the
  /// configured burst ceiling.
  #[must_use]
  #[inline]
  pub fn burst_byte_max(&self, now: Instant) -> u64 {
    let cap = self.bucket_cap();
    let available = self.token_available(now, cap);
    let room = self.cwnd.saturating_sub(self.inflight);
    available.min(room).min(cap)
  }

  /// Time until the pacing token bucket holds at least `byte` bytes (capped at
  /// `bucket_cap()`), independent of cwnd room; `Duration::ZERO` when ready or
  /// before pacing has a rate sample.
  #[must_use]
  #[inline]
  pub fn pacing_wait_for(&self, byte: u64, now: Instant) -> Duration {
    if self.pacing_rate == 0 || byte == 0 {
      return Duration::ZERO;
    }
    let cap = self.bucket_cap();
    let want = byte.min(cap);
    let avail = self.token_available(now, cap);
    if avail >= want {
      return Duration::ZERO;
    }
    Duration::from_nanos(mul_div(want - avail, NANO_PER_SEC, self.pacing_rate).max(1))
  }

  /// Bucket level at `now`, refilled at `pacing_rate` since the last stamp.
  #[must_use]
  #[inline]
  fn token_available(&self, now: Instant, cap: u64) -> u64 {
    if self.pacing_rate == 0 {
      // No pacing model yet: the batch cap alone bounds a burst.
      return cap;
    }
    let elapsed = nano(now.saturating_duration_since(self.token_stamp));
    let refill = mul_div(self.pacing_rate, elapsed, NANO_PER_SEC);
    self.token_byte.saturating_add(refill).min(cap)
  }

  /// Bytes that fit in flight at `rate` for one minimum RTT.
  #[must_use]
  #[inline]
  pub fn bdp_byte(&self, rate: u64) -> u64 {
    self
      .min_rtt
      .map_or(0, |rtt| mul_div(rate, micro(rtt), 1_000_000))
  }

  /// Recompute pacing from the congestion window and the smoothed RTT.
  #[inline]
  pub fn pace_from_cwnd(&mut self, gain_ppm: u32) {
    let srtt_us = micro(self.srtt);
    if srtt_us == 0 {
      return;
    }
    self.pacing_rate = mul_div(self.cwnd, u64::from(gain_ppm), srtt_us).max(1);
  }

  #[must_use]
  #[inline]
  pub fn rtt_prop(&self) -> Duration {
    self.srtt.saturating_sub(self.min_rtt())
  }

  /// Path queueing delay with the peer-reported ACK delay removed.
  #[must_use]
  #[inline]
  pub fn queue_delay(&self) -> Duration {
    self.rtt_prop().saturating_sub(self.ack_delay)
  }

  #[must_use]
  pub fn decision(&self, now: Instant) -> SendDecision {
    let can_send = self.inflight < self.cwnd;
    let burst = self.burst_byte_max(now);
    let burst_byte_max = u32::try_from(burst).unwrap_or(u32::MAX);
    // With tokens drained, report the wait for one refill quantum so the
    // scheduler sleeps instead of spinning; otherwise send immediately.
    let pacing_delay = if burst > 0 || self.pacing_rate == 0 {
      Duration::ZERO
    } else {
      let cap = self.bucket_cap();
      let room = self.cwnd.saturating_sub(self.inflight);
      let need = room.min(cap.min(MSS_BYTE)).max(1);
      let available = self.token_available(now, cap);
      Duration::from_nanos(mul_div(
        need.saturating_sub(available),
        NANO_PER_SEC,
        self.pacing_rate,
      ))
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

/// Accessors shared by all congestion controllers. `$tuning` is the tuning type.
#[macro_export]
macro_rules! impl_core_accessor {
  ($tuning:ty) => {
    #[must_use]
    #[inline]
    pub fn cwnd(&self) -> u64 {
      self.core.cwnd
    }

    #[must_use]
    #[inline]
    pub fn ssthresh(&self) -> u64 {
      self.core.ssthresh
    }

    #[must_use]
    #[inline]
    pub fn srtt(&self) -> ::std::time::Duration {
      self.core.srtt
    }

    #[must_use]
    #[inline]
    pub fn min_rtt(&self) -> ::std::time::Duration {
      self.core.min_rtt()
    }

    #[must_use]
    #[inline]
    pub fn inflight(&self) -> u64 {
      self.core.inflight
    }

    #[must_use]
    #[inline]
    pub fn pacing_rate(&self) -> u64 {
      self.core.pacing_rate
    }

    #[must_use]
    #[inline]
    pub fn state(&self) -> $crate::CongestionState {
      self.core.state
    }

    #[must_use]
    #[inline]
    pub fn cfg(&self) -> $crate::CongestionConfig {
      self.core.cfg
    }

    /// Replace the highspeed tuning knobs in place.
    #[inline]
    pub fn set_tuning(&mut self, tuning: $tuning) {
      self.core.tuning = tuning.sanitized();
    }

    #[must_use]
    #[inline]
    pub fn tuning(&self) -> $tuning {
      self.core.tuning
    }

    #[inline]
    pub fn on_sent(&mut self, byte: u64) {
      self.core.on_sent(byte);
    }

    #[inline]
    pub fn on_sent_at(&mut self, byte: u64, now: ::std::time::Instant) {
      self.core.on_sent_at(byte, now);
    }

    #[must_use]
    #[inline]
    pub fn decision(&self, now: ::std::time::Instant) -> $crate::SendDecision {
      self.core.decision(now)
    }

    #[must_use]
    #[inline]
    pub fn pacing_wait_for(&self, byte: u64, now: ::std::time::Instant) -> ::std::time::Duration {
      self.core.pacing_wait_for(byte, now)
    }

    #[must_use]
    #[inline]
    pub fn pto(&self) -> ::std::time::Duration {
      self.core.pto()
    }

    #[must_use]
    #[inline]
    pub fn core_ref(&self) -> &$crate::CoreState {
      &self.core
    }

    #[must_use]
    #[inline]
    pub fn into_core(self) -> $crate::CoreState {
      self.core
    }
  };
}

/// Implements [`crate::CcAlgorithm`] for congestion controllers via static
/// inherent delegation (optional second argument adds `on_loss_detail`).
#[macro_export]
macro_rules! impl_cc_algorithm {
  ($ty:ty) => {
    $crate::impl_cc_algorithm!(@impl $ty,);
  };
  ($ty:ty, detail) => {
    $crate::impl_cc_algorithm!(
      @impl $ty,
      #[inline]
      fn on_loss_detail(&mut self, sample: &$crate::LossSample, repeat_loss: bool) {
        Self::on_loss_detail(self, sample, repeat_loss);
      }
    );
  };
  (@impl $ty:ty, $($extra:tt)*) => {
    impl $crate::CcAlgorithm for $ty {
      #[inline]
      fn on_sent(&mut self, byte: u64) {
        Self::on_sent(self, byte);
      }

      #[inline]
      fn on_sent_at(&mut self, byte: u64, now: ::std::time::Instant) {
        Self::on_sent_at(self, byte, now);
      }

      #[inline]
      fn on_ack_with(
        &mut self,
        sample: &$crate::AckSample,
        owd: ::core::option::Option<::std::time::Duration>,
        app_limited: bool,
      ) {
        Self::on_ack_with(self, sample, owd, app_limited);
      }

      #[inline]
      fn on_loss(&mut self, sample: &$crate::LossSample) {
        Self::on_loss(self, sample);
      }

      #[inline]
      fn on_timeout(&mut self, now: ::std::time::Instant) {
        Self::on_timeout(self, now);
      }

      #[inline]
      fn decision(&self, now: ::std::time::Instant) -> $crate::SendDecision {
        Self::decision(self, now)
      }

      #[inline]
      fn pto(&self) -> ::std::time::Duration {
        Self::pto(self)
      }

      #[inline]
      fn snapshot(&self) -> $crate::CongestionSnapshot {
        Self::snapshot(self)
      }

      $($extra)*
    }
  };
}
