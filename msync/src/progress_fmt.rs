use std::{fmt::Write as FmtWrite, time::Duration};

const BYTES_PER_KIB: u64 = 1024;
const BYTES_PER_MIB: u64 = BYTES_PER_KIB * BYTES_PER_KIB;
const BYTES_PER_GIB: u64 = BYTES_PER_MIB * BYTES_PER_KIB;
const BITS_PER_BYTE: f64 = 8.0;
const MEGABIT_DIVISOR: f64 = 1_000_000.0;
const SECS_PER_MIN: u64 = 60;
const SECS_PER_HOUR: u64 = 3600;
const LINE_BUF_CAP: usize = 128;

/// Snapshot rendered onto each 1-second non-interactive or `-P` progress line.
#[derive(Clone, Copy, Debug)]
pub struct ProgressSample {
  pub transferred_bytes: u64,
  pub delta_bytes: u64,
  pub planned_bytes: u64,
  pub speed_bytes_per_sec: f64,
  pub ewma_bytes_per_sec: f64,
  pub idle_secs: u64,
}

/// Formats byte counts cleanly for progress output.
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
  let val = bytes as f64;
  if bytes < BYTES_PER_KIB {
    format!("{bytes} B")
  } else if bytes < BYTES_PER_MIB {
    format!("{:.1} KiB", val / BYTES_PER_KIB as f64)
  } else if bytes < BYTES_PER_GIB {
    format!("{:.2} MiB", val / BYTES_PER_MIB as f64)
  } else {
    format!("{:.2} GiB", val / BYTES_PER_GIB as f64)
  }
}

/// Formats ETA seconds into compact `s`, `m:ss`, or `h:mm` strings.
#[must_use]
pub fn format_eta(secs: u64) -> String {
  if secs < SECS_PER_MIN {
    format!("{secs}s")
  } else if secs < SECS_PER_HOUR {
    format!("{}m{:02}s", secs / SECS_PER_MIN, secs % SECS_PER_MIN)
  } else {
    format!(
      "{}h{:02}m",
      secs / SECS_PER_HOUR,
      (secs % SECS_PER_HOUR) / SECS_PER_MIN
    )
  }
}

/// Renders one non-interactive/`-P` 1-second progress telemetry line.
#[must_use]
pub fn format_progress_line(sample: &ProgressSample, stall_timeout: Duration) -> String {
  let transferred = format_bytes(sample.transferred_bytes);
  let delta = format_bytes(sample.delta_bytes);
  let mbps = (sample.speed_bytes_per_sec * BITS_PER_BYTE) / MEGABIT_DIVISOR;
  let mibs = sample.speed_bytes_per_sec / BYTES_PER_MIB as f64;

  let mut out = String::with_capacity(LINE_BUF_CAP);
  if sample.planned_bytes > 0 {
    let total = format_bytes(sample.planned_bytes);
    let _ = write!(out, "[msync] transferred={transferred} / {total}");
  } else {
    let _ = write!(out, "[msync] transferred={transferred}");
  }
  let _ = write!(
    out,
    " delta=+{delta} speed={mbps:.1} Mbps ({mibs:.2} MiB/s) eta="
  );
  if sample.planned_bytes > sample.transferred_bytes && sample.ewma_bytes_per_sec >= 1.0 {
    let remain = sample.planned_bytes - sample.transferred_bytes;
    let secs_f = (remain as f64 / sample.ewma_bytes_per_sec).ceil();
    let eta_secs = if secs_f >= u64::MAX as f64 {
      u64::MAX
    } else {
      secs_f.max(0.0) as u64
    };
    out.push_str(&format_eta(eta_secs));
  } else {
    out.push_str("--");
  }
  if sample.delta_bytes == 0 && sample.idle_secs > 0 {
    if stall_timeout.is_zero() {
      let _ = write!(out, " idle={}s", sample.idle_secs);
    } else {
      let _ = write!(
        out,
        " idle={}s/{}s",
        sample.idle_secs,
        stall_timeout.as_secs()
      );
    }
  }
  out
}
