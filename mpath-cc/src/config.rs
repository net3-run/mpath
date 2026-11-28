use std::time::Duration;

use mpath_codec::{Decode, Encode, Reader, Result, Writer};

use crate::time::{read_micro, write_micro};

/// Reference segment size used to scale additive and cubic growth.
pub const MSS_BYTE: u64 = 1_200;

/// Default burst cap for one pacing window.
pub const DEFAULT_BURST_BYTE_MAX: u32 = 64 * 1024;

const DEFAULT_INITIAL_CWND: u64 = 10 * MSS_BYTE;
const DEFAULT_MIN_CWND: u64 = 2 * MSS_BYTE;
const DEFAULT_MAX_CWND: u64 = 64 * 1024 * 1024;
const DEFAULT_PACING_GAIN_PPM: u32 = 1_000_000;
const DEFAULT_TARGET_QUEUE_DELAY: Duration = Duration::from_millis(10);
/// Upper bound on a decoded congestion window (1 GiB) to keep a hostile peer
/// from disabling the window ceiling entirely.
const MAX_CWND_SANE: u64 = 1 << 30;
/// Bounds for a decoded `Smooth` target queue delay.
const MIN_TARGET_QUEUE_DELAY: Duration = Duration::from_micros(100);
const MAX_TARGET_QUEUE_DELAY: Duration = Duration::from_secs(1);

/// Normalizes a value that is consumed as a ppm gain by non-Fixed modes.
///
/// `Fixed` stores an absolute bytes/second rate in the same field, and reliable
/// links use `u32::MAX` there to disable pacing. A switch out of Fixed must not
/// let that sentinel become a 4295x multiplicative gain.
#[must_use]
pub(crate) const fn gain_ppm_sane(ppm: u32) -> u32 {
  if ppm == 0 || ppm > 10_000_000 {
    1_000_000
  } else {
    ppm
  }
}

/// Loss, gain and backoff knobs for the `Highspeed` controller (`mpath-cc-highspeed`),
/// defaulting to BBRv3 reference values that survive long fat pipes with
/// random loss. Every field is an integer (ppm or a count), so applying them
/// stays pure `u64`/`u128` fixed point math on the ACK path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HighspeedTuning {
  /// Per-round delivered-loss rate above which probing backs off, in ppm.
  /// `20_000` tolerates 2% random loss; lossy satellite links may raise this
  /// up to `100_000` (10%).
  pub loss_thresh_ppm: u32,
  /// Multiplicative backoff applied to `inflight_hi` under sustained loss,
  /// in ppm. `800_000` is the 0.8x FASP-style retreat (never a Reno halving).
  pub beta_ppm: u32,
  /// Consecutive full loss rounds required before the beta retreat fires.
  pub loss_round_streak_min: u8,
  /// Startup pacing gain in ppm; `2_000_000` is the BBRv3 2.0x doubling gain.
  pub startup_gain_ppm: u32,
  /// ProbeBW up-phase pacing gain in ppm (`1_250_000`).
  pub up_gain_ppm: u32,
  /// ProbeBW down-phase pacing gain in ppm (`900_000`).
  pub down_gain_ppm: u32,
  /// Congestion-window gain over the bandwidth-delay product, in ppm (`2_000_000`).
  pub cwnd_gain_ppm: u32,
  /// Fraction of `inflight_hi` kept usable while cruising or probing RTT, in
  /// ppm (`850_000` leaves 15% of the bottleneck free for cross traffic).
  pub headroom_ppm: u32,
}

impl Default for HighspeedTuning {
  fn default() -> Self {
    Self {
      loss_thresh_ppm: 20_000,
      beta_ppm: 800_000,
      loss_round_streak_min: 2,
      startup_gain_ppm: 2_000_000,
      up_gain_ppm: 1_250_000,
      down_gain_ppm: 900_000,
      cwnd_gain_ppm: 2_000_000,
      headroom_ppm: 850_000,
    }
  }
}

impl HighspeedTuning {
  /// Clamp wire-supplied values into the ranges the controller assumes.
  #[must_use]
  pub fn sanitized(mut self) -> Self {
    self.loss_thresh_ppm = self.loss_thresh_ppm.clamp(1_000, 100_000);
    self.beta_ppm = self.beta_ppm.clamp(100_000, 990_000);
    self.loss_round_streak_min = self.loss_round_streak_min.max(1);
    self.startup_gain_ppm = self.startup_gain_ppm.clamp(1_000_000, 10_000_000);
    self.up_gain_ppm = self.up_gain_ppm.clamp(1_000_000, 5_000_000);
    self.down_gain_ppm = self.down_gain_ppm.clamp(100_000, 1_000_000);
    self.cwnd_gain_ppm = self.cwnd_gain_ppm.clamp(1_000_000, 10_000_000);
    self.headroom_ppm = self.headroom_ppm.clamp(100_000, 1_000_000);
    self
  }
}

impl Encode for HighspeedTuning {
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    w.u32_be(self.loss_thresh_ppm)?;
    w.u32_be(self.beta_ppm)?;
    w.u8(self.loss_round_streak_min)?;
    w.u32_be(self.startup_gain_ppm)?;
    w.u32_be(self.up_gain_ppm)?;
    w.u32_be(self.down_gain_ppm)?;
    w.u32_be(self.cwnd_gain_ppm)?;
    w.u32_be(self.headroom_ppm)
  }
}

impl<'de> Decode<'de> for HighspeedTuning {
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    Ok(
      Self {
        loss_thresh_ppm: r.u32_be()?,
        beta_ppm: r.u32_be()?,
        loss_round_streak_min: r.u8()?,
        startup_gain_ppm: r.u32_be()?,
        up_gain_ppm: r.u32_be()?,
        down_gain_ppm: r.u32_be()?,
        cwnd_gain_ppm: r.u32_be()?,
        headroom_ppm: r.u32_be()?,
      }
      .sanitized(),
    )
  }
}

/// Tuning shared by every controller instance of a path.
///
/// `tuning` is a local knob for the highspeed engine and is deliberately not
/// part of the wire form: the encoded layout matches the legacy six-field
/// format byte for byte, and a decode restores the default tuning.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CongestionConfig {
  pub initial_cwnd: u64,
  pub min_cwnd: u64,
  pub max_cwnd: u64,
  /// Pacing gain in parts per million; `1_000_000` is 1.0x.
  ///
  /// The fixed controller interprets this value as its fixed pacing rate in
  /// bytes per second instead of a gain.
  pub pacing_gain_ppm: u32,
  pub burst_byte_max: u32,
  pub target_queue_delay: Duration,
  pub tuning: HighspeedTuning,
}

impl Default for CongestionConfig {
  fn default() -> Self {
    Self {
      initial_cwnd: DEFAULT_INITIAL_CWND,
      min_cwnd: DEFAULT_MIN_CWND,
      max_cwnd: DEFAULT_MAX_CWND,
      pacing_gain_ppm: DEFAULT_PACING_GAIN_PPM,
      burst_byte_max: DEFAULT_BURST_BYTE_MAX,
      target_queue_delay: DEFAULT_TARGET_QUEUE_DELAY,
      tuning: HighspeedTuning::default(),
    }
  }
}

impl CongestionConfig {
  /// Clamps wire-supplied or caller-supplied bounds into ranges the controllers
  /// assume. The ppm field is intentionally left alone because `Fixed`
  /// interprets it as an absolute rate.
  #[must_use]
  pub fn sanitized(mut self) -> Self {
    self.max_cwnd = self.max_cwnd.clamp(1, MAX_CWND_SANE);
    self.min_cwnd = self.min_cwnd.min(self.max_cwnd);
    self.initial_cwnd = self.initial_cwnd.clamp(self.min_cwnd, self.max_cwnd);
    self.target_queue_delay = self
      .target_queue_delay
      .clamp(MIN_TARGET_QUEUE_DELAY, MAX_TARGET_QUEUE_DELAY);
    self
  }
}

impl Encode for CongestionConfig {
  fn encode(&self, w: &mut Writer<'_>) -> Result<()> {
    w.u64_be(self.initial_cwnd)?;
    w.u64_be(self.min_cwnd)?;
    w.u64_be(self.max_cwnd)?;
    w.u32_be(self.pacing_gain_ppm)?;
    w.u32_be(self.burst_byte_max)?;
    write_micro(w, self.target_queue_delay)
  }
}

impl<'de> Decode<'de> for CongestionConfig {
  fn decode(r: &mut Reader<'de>) -> Result<Self> {
    Ok(
      Self {
        initial_cwnd: r.u64_be()?,
        min_cwnd: r.u64_be()?,
        max_cwnd: r.u64_be()?,
        pacing_gain_ppm: r.u32_be()?,
        burst_byte_max: r.u32_be()?,
        target_queue_delay: read_micro(r)?,
        tuning: HighspeedTuning::default(),
      }
      .sanitized(),
    )
  }
}
