use std::{
  cell::Cell,
  future::Future,
  io::{self, IsTerminal, Write},
  rc::Rc,
  time::{Duration, Instant},
};

use hio::{
  Either, JoinHandle, select, spawn_local,
  sync::{AbortSource, Notify},
  time::sleep,
};
use mpath_hio::{HioMpConn, SlabPage};
use mpath_link::AsyncLink;

use crate::{
  Error, Result,
  progress_fmt::{ProgressSample, format_progress_line},
};

const PROGRESS_TICK: Duration = Duration::from_secs(1);
const MIN_DT_SECS: f64 = 0.001;
const EWMA_ALPHA: f64 = 0.35;
const EWMA_IDLE_DECAY: f64 = 0.85;

struct ProgressInner {
  stop: AbortSource,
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
    conn: &HioMpConn<L>,
    logical_progress: Rc<Cell<u64>>,
    planned_bytes: u64,
    print_progress: bool,
    stall_timeout: Duration,
  ) -> Self {
    let inner = Rc::new(ProgressInner {
      stop: AbortSource::new(),
      stall_notify: Notify::new(),
      stalled: Cell::new(None),
      printed_tty: Cell::new(false),
    });
    let telemetry = conn.telemetry();
    let bg_inner = Rc::clone(&inner);
    let is_tty = io::stderr().is_terminal();

    let task = spawn_local(async move {
      let base_wire = telemetry.total_byte();
      let base_logical = logical_progress.get();
      let mut prev_wire = 0u64;
      let mut prev_logical = 0u64;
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

        let wire_bytes = telemetry.total_byte().saturating_sub(base_wire);
        let wire_delta = wire_bytes.saturating_sub(prev_wire);
        prev_wire = wire_bytes;

        let logical_bytes = logical_progress.get().saturating_sub(base_logical);
        let logical_delta = logical_bytes.saturating_sub(prev_logical);
        prev_logical = logical_bytes;

        let use_logical = planned_bytes > 0 || logical_bytes > 0;
        let (disp_bytes, disp_delta) = if use_logical {
          (logical_bytes, logical_delta)
        } else {
          (wire_bytes, wire_delta)
        };
        // Control retries (GetSig/ChunkNeed) move wire bytes without moving
        // payload, so only logical progress proves the transfer is alive once
        // a byte plan exists. Otherwise retry traffic would mask a stall.
        let active_delta = if use_logical {
          logical_delta
        } else {
          wire_delta
        };

        let inst_bps = disp_delta as f64 / dt_secs;
        if active_delta > 0 {
          last_progress = now;
        }
        if disp_delta > 0 {
          ewma_bps = if ewma_bps <= 0.0 {
            inst_bps
          } else {
            EWMA_ALPHA * inst_bps + (1.0 - EWMA_ALPHA) * ewma_bps
          };
        } else {
          ewma_bps *= EWMA_IDLE_DECAY;
        }

        let idle = now.saturating_duration_since(last_progress);
        let idle_secs = if active_delta > 0 { 0 } else { idle.as_secs() };

        if print_progress {
          let line = format_progress_line(
            &ProgressSample {
              transferred_bytes: disp_bytes,
              delta_bytes: disp_delta,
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
          bg_inner.stalled.set(Some((idle.as_secs(), disp_bytes)));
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
    match select(fut, self.wait_stall()).await {
      Either::Left(res) => res,
      Either::Right(()) => {
        let (idle_secs, transferred_bytes) = self.inner.stalled.get().unwrap_or((0, 0));
        Err(Error::Stalled {
          idle_secs,
          transferred_bytes,
        })
      }
    }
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
    self.inner.stop.abort();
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
  if inner.stop.is_aborted() {
    return true;
  }
  matches!(
    select(inner.stop.aborted(), sleep(tick)).await,
    Either::Left(())
  )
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
