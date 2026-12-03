use std::time::Duration;

/// What the scheduler may send on one path right now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SendDecision {
  /// Whether the congestion window has room. When false the caller waits for
  /// an ACK rather than scheduling a timer.
  pub can_send: bool,
  /// Time still to wait before the next pacing window opens.
  pub pacing_delay: Duration,
  pub cwnd: u64,
  pub inflight: u64,
  /// Batch cap for one wakeup; never above the configured cap or `cwnd`.
  /// The caller still applies the path MTU and queue space.
  pub burst_byte_max: u32,
}
