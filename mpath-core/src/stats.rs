use std::time::Duration;

use crate::session::SessionState;

/// Aggregate view of one session, computed on demand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionStats {
  pub state: Option<SessionState>,
  pub conv_id: u32,
  pub path_cnt: usize,
  pub active_path_cnt: usize,
  /// Sum of lane congestion windows in bytes.
  pub cwnd: u64,
  /// Sum of lane in-flight bytes.
  pub inflight: u64,
  /// Sum of per-path max-filtered delivery rates, bytes per second.
  pub delivery_rate_bps: u64,
  /// Sum of active highspeed-lane pacing rates, bytes per second.
  pub pacing_rate_bps: u64,
  /// Smallest path srtt.
  pub srtt: Duration,
  /// Largest path queue delay.
  pub queue_delay: Duration,
  /// Worst path loss estimate in ppm.
  pub loss_ppm: u32,
  /// Total packets retransmitted by this session (FR/NACK/PTO/rtx queue).
  pub retransmit_pkt_cnt: u64,
  /// Receive-side buffered bytes.
  pub buffered: u64,
  /// Send-side queued bytes.
  pub send_queue: u64,
}
