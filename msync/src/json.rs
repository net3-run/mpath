use std::fmt::Write as _;

use mpath_cc::CongestionMode;
use sonic_rs::json;

use crate::SyncStats;

/// Canonical lowercase label for a [`CongestionMode`].
#[must_use]
pub const fn cc_mode_str(mode: CongestionMode) -> &'static str {
  match mode {
    CongestionMode::Highspeed => "highspeed",
    CongestionMode::Smooth => "smooth",
    CongestionMode::Balanced => "balanced",
    CongestionMode::Fixed => "fixed",
  }
}

/// Formats [`SyncStats`] as a single-line JSON object.
#[must_use]
pub fn format_stat_json(stat: &SyncStats) -> String {
  let mbps = if stat.throughput_mbps.is_finite() {
    stat.throughput_mbps
  } else {
    0.0
  };
  let mut root_digest = String::with_capacity(stat.root_digest.as_bytes().len() * 2);
  for byte in stat.root_digest.as_bytes() {
    let _ = write!(root_digest, "{byte:02x}");
  }
  let value = json!({
    "elapsed_ms": stat.elapsed_ms,
    "total_files": stat.total_files,
    "logical_bytes": stat.logical_bytes,
    "wire_bytes": stat.wire_bytes,
    "compressed_bytes": stat.compressed_bytes,
    "reused_bytes": stat.reused_bytes,
    "throughput_mbps": mbps,
    "cc_mode": cc_mode_str(stat.cc_mode),
    "ports_used": stat.ports_used as u64,
    "loss_retransmits": stat.loss_retransmits,
    "loss_ppm": stat.loss_ppm,
    "dry_run": stat.dry_run,
    "root_digest": root_digest,
  });
  sonic_rs::to_string(&value).unwrap_or_else(|_| "{}".to_owned())
}
