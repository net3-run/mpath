use std::time::{Duration, Instant};

use crate::{
  decision::SendDecision,
  sample::{AckSample, LossSample},
  snapshot::CongestionSnapshot,
};

/// Pluggable path-local congestion control algorithm.
///
/// Built-in strategy crates implement this trait alongside static enum dispatch
/// in `mpath-cc-mix`, allowing transports such as `mpath-core` to swap
/// congestion algorithms without heap boxing.
pub trait CcAlgorithm {
  fn on_sent(&mut self, byte: u64);

  fn on_sent_at(&mut self, byte: u64, now: Instant);

  fn on_ack_with(&mut self, sample: &AckSample, owd: Option<Duration>, app_limited: bool);

  fn on_loss(&mut self, sample: &LossSample);

  /// Loss notification distinguishing repeat losses (`reinject >= 1`, LADR
  /// `>=2`-retrans signal) from first-time losses.
  #[inline]
  fn on_loss_detail(&mut self, sample: &LossSample, repeat_loss: bool) {
    let _ = repeat_loss;
    self.on_loss(sample);
  }

  fn on_timeout(&mut self, now: Instant);

  fn decision(&self, now: Instant) -> SendDecision;

  fn pto(&self) -> Duration;

  fn snapshot(&self) -> CongestionSnapshot;
}
