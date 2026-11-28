use std::path::PathBuf;

use aok::{OK, Void};
use msync::{CHUNK_HARD_MAX, SyncConfig};

#[test]
fn tx_queue_can_hold_one_hard_max_chunk() -> Void {
  let cfg = SyncConfig::new(PathBuf::from("."));
  assert!(
    cfg.mp.tx_buf_max_clamped() >= CHUNK_HARD_MAX as u64 + 4096,
    "per-stream queue cap {} must exceed one legal chunk ({} bytes) plus framing",
    cfg.mp.tx_buf_max_clamped(),
    CHUNK_HARD_MAX
  );
  OK
}
