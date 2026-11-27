use std::{
  cell::Cell,
  fmt::Write as FmtWrite,
  future::{Future, poll_fn},
  io::{self, IsTerminal, Write},
  pin::pin,
  rc::Rc,
  task::Poll,
  time::{Duration, Instant},
};

use mpath_link::AsyncLink;
use mpath_qio::{QioMpConn, SlabPage};
use qio::{JoinHandle, spawn_local, sync::Notify, time::sleep};

use crate::{Error, Result};

const PROGRESS_TICK: Duration = Duration::from_secs(1);
const MIN_DT_SECS: f64 = 0.001;
const EWMA_ALPHA: f64 = 0.35;
const EWMA_IDLE_DECAY: f64 = 0.85;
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
pub(crate) struct ProgressSample {
  pub transferred_bytes: u64,
  pub delta_bytes: u64,
  pub planned_bytes: u64,
  pub speed_bytes_per_sec: f64,
  pub ewma_bytes_per_sec: f64,
  pub idle_secs: u64,
}

struct ProgressInner {
  stopped: Cell<bool>,
  stop_notify: Notify,
  stall_notify: Notify,
  stalled: Cell<Option<(u64, u64)>>,
  printed_tty: Cell<bool>,
}

/// Asynchronous 1-second progress reporter and zero-delta stall watchdog.
pub(crate) struct ProgressHandle {
  inner: Rc<ProgressInner>,
  task: Option<JoinHandle<()>>,
}

impl ProgressHandle {
  /// Spawns a reactor-local 1s progress ticker and stall detector for `conn`.
  pub(crate) fn spawn<L: AsyncLink<SlabPage> + 'static>(
    conn: &QioMpConn<L>,
    planned_bytes: u64,
    print_progress: bool,
    stall_timeout: Duration,
  ) -> Self {
    let inner = Rc::new(ProgressInner {
      stopped: Cell::new(false),
      stop_notify: Notify::new(),
      stall_notify: Notify::new(),
      stalled: Cell::new(None),
      printed_tty: Cell::new(false),
    });
    let telemetry = conn.telemetry();
    let bg_inner = Rc::clone(&inner);
    let is_tty = io::stderr().is_terminal();

    let task = spawn_local(async move {
      let base_bytes = telemetry.total_byte();
      let mut prev_bytes = 0u64;
      let mut prev_at = Instant::now();
      let mut last_progress = prev_at;
      let mut ewma_bps = 0.0f64;

      loop {
        if wait_tick_or_stop(PROGRESS_TICK, &bg_inner).await {
          break;
        }
        let now = Instant::now();
        let dt_secs = now
          .saturating_duration_since(prev_at)
          .as_secs_f64()
          .max(MIN_DT_SECS);
        prev_at = now;

        let net_bytes = telemetry.total_byte().saturating_sub(base_bytes);
        let delta = net_bytes.saturating_sub(prev_bytes);
        prev_bytes = net_bytes;

        let inst_bps = delta as f64 / dt_secs;
        if delta > 0 {
          last_progress = now;
          ewma_bps = if ewma_bps <= 0.0 {
            inst_bps
          } else {
            EWMA_ALPHA * inst_bps + (1.0 - EWMA_ALPHA) * ewma_bps
          };
        } else {
          ewma_bps *= EWMA_IDLE_DECAY;
        }

        let idle = now.saturating_duration_since(last_progress);
        let idle_secs = if delta > 0 { 0 } else { idle.as_secs() };

        if print_progress {
          let line = format_progress_line(
            &ProgressSample {
              transferred_bytes: net_bytes,
              delta_bytes: delta,
              planned_bytes,
              speed_bytes_per_sec: inst_bps,
              ewma_bytes_per_sec: ewma_bps,
              idle_secs,
            },
            stall_timeout,
          );
          emit_progress_line(&line, is_tty, &bg_inner);
        }

        if !stall_timeout.is_zero() && idle >= stall_timeout {
          flush_tty_newline(&bg_inner);
          bg_inner.stalled.set(Some((idle.as_secs(), net_bytes)));
          bg_inner.stall_notify.notify_waiter_li();
          break;
        }
      }
    });

    Self {
      inner,
      task: Some(task),
    }
  }

  /// Races `fut` against the stall watchdog, returning `Error::Stalled` on freeze.
  pub(crate) async fn race_stall<F, T>(&self, fut: F) -> Result<T>
  where
    F: Future<Output = Result<T>>,
  {
    let mut transfer = pin!(fut);
    let mut stalled = pin!(self.wait_stall());
    poll_fn(|cx| {
      if let Poll::Ready(res) = transfer.as_mut().poll(cx) {
        return Poll::Ready(res);
      }
      if stalled.as_mut().poll(cx).is_ready() {
        let (idle_secs, transferred_bytes) = self.inner.stalled.get().unwrap_or((0, 0));
        return Poll::Ready(Err(Error::Stalled {
          idle_secs,
          transferred_bytes,
        }));
      }
      Poll::Pending
    })
    .await
  }

  /// Signals the background task to stop and awaits its clean shutdown.
  pub(crate) async fn finish(mut self) {
    self.signal_stop();
    if let Some(task) = self.task.take() {
      let _ = task.await;
    }
    flush_tty_newline(&self.inner);
  }

  async fn wait_stall(&self) {
    loop {
      if self.inner.stalled.get().is_some() {
        return;
      }
      self.inner.stall_notify.notified().await;
    }
  }

  fn signal_stop(&self) {
    self.inner.stopped.set(true);
    self.inner.stop_notify.notify_waiter_li();
  }
}

impl Drop for ProgressHandle {
  fn drop(&mut self) {
    self.signal_stop();
    flush_tty_newline(&self.inner);
  }
}

/// Runs `fut` with optional stall watchdog protection.
pub(crate) async fn run_opt_stall<F, T>(progress: Option<&ProgressHandle>, fut: F) -> Result<T>
where
  F: Future<Output = Result<T>>,
{
  match progress {
    Some(handle) => handle.race_stall(fut).await,
    None => fut.await,
  }
}

async fn wait_tick_or_stop(tick: Duration, inner: &ProgressInner) -> bool {
  if inner.stopped.get() {
    return true;
  }
  let mut timer = pin!(sleep(tick));
  let mut stopped = pin!(inner.stop_notify.notified());
  poll_fn(|cx| {
    if inner.stopped.get() || stopped.as_mut().poll(cx).is_ready() {
      return Poll::Ready(true);
    }
    if timer.as_mut().poll(cx).is_ready() {
      return Poll::Ready(false);
    }
    Poll::Pending
  })
  .await
}

fn emit_progress_line(line: &str, is_tty: bool, inner: &ProgressInner) {
  if is_tty {
    eprint!("\r{line}\x1b[K");
    let _ = io::stderr().flush();
    inner.printed_tty.set(true);
  } else {
    eprintln!("{line}");
  }
}

fn flush_tty_newline(inner: &ProgressInner) {
  if inner.printed_tty.replace(false) {
    eprintln!();
  }
}

/// Formats byte counts cleanly for progress output.
#[must_use]
pub(crate) fn format_bytes(bytes: u64) -> String {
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
pub(crate) fn format_eta(secs: u64) -> String {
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
pub(crate) fn format_progress_line(sample: &ProgressSample, stall_timeout: Duration) -> String {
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

#[cfg(test)]
mod tests {
  use super::*;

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
}
