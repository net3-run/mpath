use std::time::Duration;

use mpath_codec::{Decode, Reader};
use msync::{
  SyncFrame,
  progress_fmt::{ProgressSample, format_bytes, format_eta, format_progress_line},
};

#[ctor::ctor(unsafe)]
fn _log_init() {
  log_init::init();
}

#[test]
fn format_bytes_scales_units() {
  assert_eq!(format_bytes(0), "0 B");
  assert_eq!(format_bytes(512), "512 B");
  assert_eq!(format_bytes(1536), "1.5 KiB");
  assert_eq!(format_bytes(5 * 1024 * 1024 / 2), "2.50 MiB");
  assert_eq!(format_bytes(3 * 1024 * 1024 * 1024), "3.00 GiB");
}

#[test]
fn format_eta_scales_units() {
  assert_eq!(format_eta(0), "0s");
  assert_eq!(format_eta(45), "45s");
  assert_eq!(format_eta(125), "2m05s");
  assert_eq!(format_eta(3900), "1h05m");
}

#[test]
fn format_progress_line_active_and_stalled() {
  let active = format_progress_line(
    &ProgressSample {
      transferred_bytes: 10 * 1024 * 1024,
      delta_bytes: 2 * 1024 * 1024,
      planned_bytes: 30 * 1024 * 1024,
      speed_bytes_per_sec: 2.0 * 1024.0 * 1024.0,
      ewma_bytes_per_sec: 2.0 * 1024.0 * 1024.0,
      idle_secs: 0,
    },
    Duration::from_secs(60),
  );
  assert!(active.contains("[msync] transferred=10.00 MiB / 30.00 MiB"));
  assert!(active.contains("delta=+2.00 MiB"));
  assert!(active.contains("speed=16.8 Mbps (2.00 MiB/s)"));
  assert!(active.contains("eta=10s"));
  assert!(!active.contains("idle="));

  let stalled = format_progress_line(
    &ProgressSample {
      transferred_bytes: 512 * 1024,
      delta_bytes: 0,
      planned_bytes: 0,
      speed_bytes_per_sec: 0.0,
      ewma_bytes_per_sec: 0.0,
      idle_secs: 15,
    },
    Duration::from_secs(60),
  );
  assert!(stalled.contains("[msync] transferred=512.0 KiB delta=+0 B"));
  assert!(stalled.contains("eta=-- idle=15s/60s"));
}

#[test]
fn decode_vec_rejects_inflated_length_without_oom() {
  // Tag 6 (RbsrRangeResp) -> req_id + matched + subslice_li varint length exceeding payload.
  let raw = [6u8, 0, 0, 0, 1, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F];
  let mut r = Reader::new(&raw);
  assert!(SyncFrame::decode(&mut r).is_err());

  // Tag 15 (NotifyDelta) -> u64 epoch + upsert_li varint length exceeding payload.
  let raw_delta = [15u8, 0, 0, 0, 0, 0, 0, 0, 1, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F];
  let mut r2 = Reader::new(&raw_delta);
  assert!(SyncFrame::decode(&mut r2).is_err());
}
