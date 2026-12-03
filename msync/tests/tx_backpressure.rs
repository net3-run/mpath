//! Outbound backlog window and `send_full` gating regressions.

use std::time::Duration;

use mpath_core::SessionStats;
use msync::test_support::{MIN_TX_BACKLOG_BYTE, TxScheduler, send_queue_limit};

#[test]
fn send_queue_limit_floors_at_4mib() {
  let st = SessionStats::default();
  assert_eq!(send_queue_limit(&st), MIN_TX_BACKLOG_BYTE);
}

#[test]
fn send_queue_limit_tracks_four_bdp() {
  let st = SessionStats {
    delivery_rate_bps: 100 * 1024 * 1024,
    srtt: Duration::from_millis(100),
    ..SessionStats::default()
  };
  // 100 MB/s * 100 ms = 10 MiB BDP, so the ceiling is 40 MiB.
  assert_eq!(send_queue_limit(&st), 40 * 1024 * 1024);
}

#[test]
fn send_full_suppresses_submittable_work() {
  let mut sched = TxScheduler::new();
  sched.queued_pack.push_back((0, Vec::new()));
  assert!(sched.has_submittable());
  sched.send_full = true;
  assert!(!sched.has_submittable());
}
