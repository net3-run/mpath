use std::fmt::Write;

use mpath_cc::CongestionMode;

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

/// Formats [`SyncStats`] as a single-line JSON object without `serde`.
#[must_use]
pub fn format_stat_json(stat: &SyncStats) -> String {
  let mbps = if stat.throughput_mbps.is_finite() {
    stat.throughput_mbps
  } else {
    0.0
  };
  let mut out = String::with_capacity(280);
  let _ = write!(
    out,
    "{{\"elapsed_ms\":{},\"total_files\":{},\"logical_bytes\":{},\"wire_bytes\":{},\"compressed_bytes\":{},\"reused_bytes\":{},\"throughput_mbps\":{mbps:.3},\"cc_mode\":\"{}\",\"ports_used\":{},\"loss_retransmits\":{},\"loss_ppm\":{},\"dry_run\":{},\"root_digest\":\"",
    stat.elapsed_ms,
    stat.total_files,
    stat.logical_bytes,
    stat.wire_bytes,
    stat.compressed_bytes,
    stat.reused_bytes,
    cc_mode_str(stat.cc_mode),
    stat.ports_used,
    stat.loss_retransmits,
    stat.loss_ppm,
    stat.dry_run,
  );
  for byte in stat.root_digest.as_bytes() {
    let _ = write!(out, "{byte:02x}");
  }
  out.push_str("\"}");
  out
}
