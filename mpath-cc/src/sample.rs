use std::time::{Duration, Instant};

/// One acknowledgement delivered for a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AckSample {
  pub now: Instant,
  pub pkt_num: u64,
  pub acked_byte: u32,
  pub rtt: Duration,
  /// Peer-reported acknowledgement delay, excluded from queueing delay.
  pub ack_delay: Duration,
  /// Total bytes delivered on the path when this ACK arrived.
  pub delivered: u64,
  pub delivered_time: Instant,
}

/// One loss or timeout event reported for a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LossSample {
  pub now: Instant,
  pub pkt_num: u64,
  pub lost_byte: u32,
  /// Set when the loss burst is not repaired by a single recovery round.
  pub persistent: bool,
}
