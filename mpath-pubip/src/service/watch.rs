use std::{
  rc::Rc,
  time::{Duration, Instant},
};

use hio::{Either, select, time::sleep};
use log::{debug, warn};

use super::ServiceCore;
use crate::{
  addr::scan_local_iface_li,
  deadline_after,
  netmon::{NetChangeKind, NetChangeSource},
};

enum WakeReason {
  TimerOrRefresh,
  NetChange,
  MonitorErr,
  Stop,
}

async fn wait_next_wake<M: NetChangeSource>(
  core: &ServiceCore,
  monitor: &mut M,
  wait_dur: Duration,
) -> WakeReason {
  if core.stop.is_aborted() {
    return WakeReason::Stop;
  }
  if core.pending_refresh.replace(false) {
    return WakeReason::TimerOrRefresh;
  }
  let timer = async {
    match select(sleep(wait_dur), core.refresh_notify.notified()).await {
      Either::Left(()) => WakeReason::TimerOrRefresh,
      Either::Right(()) => {
        core.pending_refresh.set(false);
        WakeReason::TimerOrRefresh
      }
    }
  };
  let net = async {
    match monitor.next_change().await {
      Ok(ev) => {
        debug!("net change event: {ev:?}");
        WakeReason::NetChange
      }
      Err(err) => {
        warn!("net monitor error: {err}");
        WakeReason::MonitorErr
      }
    }
  };
  let any = async { select(timer, net).await };
  match select(core.stop.aborted(), any).await {
    Either::Left(()) => WakeReason::Stop,
    Either::Right(Either::Left(reason) | Either::Right(reason)) => reason,
  }
}

async fn debounce_burst<M: NetChangeSource>(core: &ServiceCore, monitor: &mut M) {
  let debounce_end = deadline_after(core.cfg.debounce_window);
  loop {
    let rem = debounce_end.saturating_duration_since(Instant::now());
    if rem.is_zero() || core.stop.is_aborted() {
      return;
    }
    let sleep_fut = sleep(rem);
    let net_fut = monitor.next_change();
    match select(core.stop.aborted(), select(sleep_fut, net_fut)).await {
      Either::Left(()) | Either::Right(Either::Left(())) => return,
      Either::Right(Either::Right(Ok(ev))) => {
        if ev.kind == NetChangeKind::LinkDown {
          debug!("debouncing link down event: {ev:?}");
        }
      }
      Either::Right(Either::Right(Err(_))) => return,
    }
  }
}

pub(super) async fn run_service_loop<M: NetChangeSource>(core: Rc<ServiceCore>, mut monitor: M) {
  let mut fail_shift = 0u32;

  loop {
    if core.stop.is_aborted() {
      break;
    }
    let snap = super::probe::probe_once_core(&core).await;
    if !snap.online || snap.v4.is_some() || snap.v6.is_some() {
      fail_shift = 0;
    } else {
      fail_shift = (fail_shift + 1).min(5);
    }

    let base_wait = if !snap.online {
      core.cfg.refresh_interval
    } else if snap.v4.is_none() && snap.v6.is_none() {
      core
        .cfg
        .backoff_base
        .saturating_mul(1u32 << fail_shift)
        .min(core.cfg.backoff_cap)
    } else if snap.v4.is_none() || snap.v6.is_none() {
      core
        .cfg
        .missing_family_interval
        .min(core.cfg.refresh_interval)
    } else {
      core.cfg.refresh_interval
    };

    // Add +/- 10% jitter so fleets never synchronize probe bursts.
    let jitter_pct = fastrand::u32(90..=110);
    let wait_dur = base_wait.saturating_mul(jitter_pct) / 100;

    match wait_next_wake(&core, &mut monitor, wait_dur).await {
      WakeReason::Stop => break,
      WakeReason::MonitorErr => {
        if let Either::Left(()) = select(core.stop.aborted(), sleep(Duration::from_secs(5))).await {
          break;
        }
        continue;
      }
      WakeReason::TimerOrRefresh => {}
      WakeReason::NetChange => {
        fail_shift = 0;
        let info = scan_local_iface_li();
        if !info.has_non_loopback_up {
          let offline = super::PubIpSnapshot {
            online: false,
            ..*core.snap.borrow()
          };
          core.publish(offline);
        }
        debounce_burst(&core, &mut monitor).await;
        if core.stop.is_aborted() {
          break;
        }
      }
    }
  }
  warn!("pubip background loop stopped");
}
