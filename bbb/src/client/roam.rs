//! Background link recovery (roaming) and its status banner deadlines.

use std::{
  cell::RefCell,
  env,
  future::pending,
  mem,
  net::SocketAddr,
  rc::Rc,
  time::{Duration, Instant},
};

use bbb_term::StatusBanner;
use hio::{
  Either, JoinHandle,
  chan::{MAsyncTx, mpsc},
  select, spawn_local,
  time::{sleep, timeout},
};
use mpath_boot::{dial_mux_tcp_any, roam_obfs_udp};
use mpath_link::LinkAddr;
use mpath_obfs::ObfsKey;

use super::{PathAdder, ROAM_TEST_ENV_SEC, ROAM_TEST_ENV_SSH_ONLY};
use crate::reconnect::{ReconnectCtx, reconnect_over_ssh, spawn_tcp_lane};

/// Minimum unacknowledged outbound silence before background roaming begins.
const ROAM_SILENCE_TRIGGER: Duration = Duration::from_millis(600);
/// Shorter probe budget after waking from OS sleep (`SIGCONT`/wall-clock jump).
const ROAM_WAKE_TRIGGER: Duration = Duration::from_millis(300);
/// Head start for UDP before the TCP simultaneous-open race joins in.
const ROAM_TCP_RACE_DELAY: Duration = Duration::from_millis(250);
const BANNER_AFTER: Duration = Duration::from_secs(2);
const RECONNECT_BACKOFF_SEC_LI: &[u64] = &[2, 3, 5, 8, 10];
/// Recovery budgets: a roaming client has no working path, so wait out slow RTTs.
const ROAM_UDP_PUNCH_TIMEOUT: Duration = Duration::from_millis(2500);
const ROAM_TCP_DIAL_TIMEOUT: Duration = Duration::from_secs(4);
/// Ceiling for one full recovery attempt (fast lanes + SSH re-bootstrap + punch).
const ROAM_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(60);
/// Banner countdown refresh cadence while a reconnect is pending or active.
const BANNER_TICK: Duration = Duration::from_secs(1);

/// Shown when recovery proves the peer no longer holds this session.
pub const RECONNECT_LOST_TEXT: &str =
  "bbb: 远端会话已不存在（守护进程重启或超时回收），请按 Ctrl-C 后重新连接";

/// One recovery attempt result delivered to the session loop.
pub(super) const ROAM_DONE_FINISHED: u8 = 0;
pub(super) const ROAM_DONE_LOST: u8 = 1;

/// Escalating auto-reconnect backoff schedule in seconds after connection silence.
#[must_use]
pub fn reconnect_backoff_sec(attempt_cnt: u32) -> u64 {
  let idx = usize::try_from(attempt_cnt).unwrap_or(usize::MAX);
  RECONNECT_BACKOFF_SEC_LI
    .get(idx)
    .or_else(|| RECONNECT_BACKOFF_SEC_LI.last())
    .copied()
    .unwrap_or(10)
}

/// Formats the localized auto-reconnect countdown status banner.
#[must_use]
pub fn reconnect_banner_text(
  silence: Duration,
  attempt_cnt: u32,
  next_retry_at: Option<Instant>,
  reconnecting: bool,
  now: Instant,
) -> String {
  if reconnecting {
    return format!(
      "bbb: 失联 {}s，正在重连 (第 {} 次)...",
      silence.as_secs(),
      attempt_cnt.max(1)
    );
  }
  let rem_sec = next_retry_at
    .map_or(0, |at| {
      at.saturating_duration_since(now).as_secs_f64().ceil() as u64
    })
    .max(1);
  format!(
    "bbb: 失联 {}s，{}s 后自动重连 (第 {} 次)",
    silence.as_secs(),
    rem_sec,
    attempt_cnt + 1
  )
}

pub(super) struct RoamTracker {
  key: ObfsKey,
  /// Last known peer candidates, refreshed by every successful re-bootstrap.
  cand: Rc<RefCell<RoamCand>>,
  /// Present for SSH sessions: the only control channel that survives a hostile network.
  reconnect: Option<Rc<ReconnectCtx>>,
  attempt_cnt: u32,
  attempt_id: u64,
  next_retry_at: Option<Instant>,
  reconnecting: bool,
  active_task: Option<JoinHandle<()>>,
  /// Timestamp of the earliest outbound frame still awaiting any peer reply.
  probe_at: Option<Instant>,
  probe_trigger: Duration,
  /// Diagnostic hook: force one recovery attempt at this instant (see [`ROAM_TEST_ENV_SEC`]).
  force_at: Option<Instant>,
  /// Diagnostic hook: skip the stale-candidate lanes so only the SSH bootstrap can recover.
  skip_cand: bool,
  /// Set when the peer reported that the session is gone: retrying cannot help.
  give_up: bool,
}

/// Peer candidates captured at bootstrap and refreshed after each SSH re-bootstrap.
#[derive(Clone, Debug, Default)]
struct RoamCand {
  srv_udp_li: Vec<LinkAddr>,
  tcp_sa_li: Vec<SocketAddr>,
}

impl Drop for RoamTracker {
  fn drop(&mut self) {
    if let Some(task) = self.active_task.take() {
      task.abort();
    }
  }
}

impl RoamTracker {
  pub(super) fn new(
    key: ObfsKey,
    srv_udp_li: Vec<LinkAddr>,
    tcp_sa_li: Vec<SocketAddr>,
    reconnect: Option<Rc<ReconnectCtx>>,
  ) -> Self {
    Self {
      key,
      cand: Rc::new(RefCell::new(RoamCand {
        srv_udp_li,
        tcp_sa_li,
      })),
      reconnect,
      attempt_cnt: 0,
      attempt_id: 0,
      next_retry_at: None,
      reconnecting: false,
      active_task: None,
      probe_at: None,
      probe_trigger: ROAM_SILENCE_TRIGGER,
      force_at: env::var(ROAM_TEST_ENV_SEC)
        .ok()
        .and_then(|raw| raw.parse::<u64>().ok())
        .map(|sec| Instant::now() + Duration::from_secs(sec)),
      skip_cand: env::var_os(ROAM_TEST_ENV_SSH_ONLY).is_some(),
      give_up: false,
    }
  }

  /// Retry counter clamped for snapshot encoding.
  pub(super) fn attempt_cnt_u16(&self) -> u16 {
    u16::try_from(self.attempt_cnt).unwrap_or(u16::MAX)
  }

  /// Whole seconds until the next scheduled re-punch, `0` when none is pending.
  pub(super) fn retry_sec(&self) -> u32 {
    self.next_retry_at.map_or(0, |at| {
      let left = at.saturating_duration_since(Instant::now());
      u32::try_from(
        left
          .as_secs()
          .saturating_add(u64::from(left.subsec_nanos() > 0)),
      )
      .unwrap_or(u32::MAX)
    })
  }

  pub(super) fn reconnecting(&self) -> bool {
    self.reconnecting
  }

  pub(super) fn retry_pending(&self) -> bool {
    self.next_retry_at.is_some()
  }

  /// Arms an unacknowledged-outbound probe deadline; healthy idle stays silent until the next heartbeat.
  pub(super) fn on_outbound(&mut self, now: Instant, srtt: Duration) {
    if self.probe_at.is_none() {
      self.probe_at = Some(now);
      self.probe_trigger = srtt.saturating_mul(3).max(ROAM_SILENCE_TRIGGER);
    }
  }

  /// Arms an immediate shorter probe after waking from OS sleep.
  pub(super) fn on_wake_probe(&mut self, now: Instant) {
    self.probe_at = Some(now);
    self.probe_trigger = ROAM_WAKE_TRIGGER;
  }

  /// Clears a pending outbound probe if `mpath` observed peer traffic at or after `probe_at`.
  pub(super) fn sync_recv(&mut self, last_recv_at: Instant) {
    if self.probe_at.is_some_and(|at| last_recv_at >= at) {
      self.reset();
    }
  }

  pub(super) fn reset(&mut self) {
    if let Some(task) = self.active_task.take() {
      task.abort();
    }
    self.attempt_id = self.attempt_id.wrapping_add(1);
    self.attempt_cnt = 0;
    self.next_retry_at = None;
    self.reconnecting = false;
    self.probe_at = None;
    self.give_up = false;
  }

  /// Earliest instant at which the session loop must wake for roaming or banner work.
  ///
  /// Returns `None` while healthy and idle so the caller sleeps all the way until its next heartbeat.
  pub(super) fn next_deadline(&self, now: Instant, last_recv_at: Instant) -> Option<Instant> {
    if self.give_up {
      return None;
    }
    let mut next: Option<Instant> = None;
    let mut set_min = |at: Instant| {
      next = Some(next.map_or(at, |cur| cur.min(at)));
    };
    if let Some(at) = self.force_at {
      set_min(at.max(now));
    }
    if self.reconnecting {
      // The active task reports through `roam_done_rx`; only refresh the countdown text.
      set_min(now + BANNER_TICK);
    } else if self.next_retry_at.is_some() || self.probe_at.is_some() {
      if let Some(at) = self.next_retry_at {
        set_min(at.max(now));
      } else if let Some(at) = self.probe_at {
        set_min((at + self.probe_trigger).max(now));
      }
      set_min(last_recv_at + BANNER_AFTER);
      if self.next_retry_at.is_some() || now.saturating_duration_since(last_recv_at) >= BANNER_AFTER
      {
        set_min(now + BANNER_TICK);
      }
    }
    next
  }

  pub(super) fn status_banner(&mut self, silence: Duration, now: Instant) -> Option<StatusBanner> {
    // Arm recovery once an outbound packet or heartbeat has gone unacknowledged past
    // `max(3 * srtt, 600ms)`. Healthy idle periods never trigger false roaming.
    if self.next_retry_at.is_none()
      && !self.reconnecting
      && let Some(probe_at) = self.probe_at
      && now.saturating_duration_since(probe_at) >= self.probe_trigger
    {
      self.next_retry_at = Some(now);
    }
    if self.give_up {
      return Some(StatusBanner {
        text: RECONNECT_LOST_TEXT.to_owned(),
      });
    }
    if (!self.reconnecting && self.probe_at.is_none()) || silence < BANNER_AFTER {
      return None;
    }
    Some(StatusBanner {
      text: reconnect_banner_text(
        silence,
        self.attempt_cnt,
        self.next_retry_at,
        self.reconnecting,
        now,
      ),
    })
  }

  pub(super) fn due(&self, now: Instant) -> bool {
    if self.reconnecting || self.give_up {
      return false;
    }
    if self.force_at.is_some_and(|at| now >= at) {
      return true;
    }
    self.next_retry_at.is_some_and(|at| now >= at)
  }

  /// Consumes the one-shot diagnostic trigger so a forced attempt does not repeat forever.
  fn take_forced(&mut self) {
    self.force_at = None;
  }

  pub(super) fn start_recovery(
    &mut self,
    adder: PathAdder,
    done_tx: MAsyncTx<mpsc::Ring<(u64, u8)>>,
  ) {
    if self.reconnecting {
      return;
    }
    self.attempt_id = self.attempt_id.wrapping_add(1);
    let attempt_id = self.attempt_id;
    self.attempt_cnt = self.attempt_cnt.saturating_add(1);
    self.reconnecting = true;
    self.take_forced();
    let key = self.key;
    let cand = Rc::clone(&self.cand);
    let reconnect = self.reconnect.clone();
    let skip_cand = self.skip_cand;
    self.active_task = Some(spawn_local(async move {
      // Every attempt is bounded: a stuck connect must not freeze roaming forever.
      let attempt = async {
        if !skip_cand && recover_with_candidate(&cand, key, &adder).await {
          return ROAM_DONE_FINISHED;
        }
        // Stale candidates cannot describe a moved client: only a fresh SSH bootstrap can
        // exchange new punch profiles with the peer. This is the path that rescues a session
        // from an expired NAT mapping or a network that silently blocks punched UDP.
        let Some(ctx) = reconnect else {
          return ROAM_DONE_FINISHED;
        };
        match reconnect_over_ssh(&ctx, key).await {
          Ok(mut found) => {
            let tcp_sa_li = mem::take(&mut found.tcp_sa_li);
            {
              let mut c = cand.borrow_mut();
              c.srv_udp_li = mem::take(&mut found.srv_udp_li);
              c.tcp_sa_li = tcp_sa_li.clone();
            }
            if found.recreated {
              // The peer rebuilt the session, so every existing path belongs to a dead
              // conversation: report it instead of adding lanes that can never come up.
              return ROAM_DONE_LOST;
            }
            let _ = adder.add_punched_path_li(mem::take(&mut found.path_li));
            spawn_tcp_lane(adder.clone(), &tcp_sa_li, key);
          }
          Err(err) => log::warn!("bbb roam: ssh re-bootstrap failed: {err}"),
        }
        ROAM_DONE_FINISHED
      };
      let outcome = match timeout(ROAM_ATTEMPT_TIMEOUT, attempt).await {
        Ok(outcome) => outcome,
        Err(_) => {
          log::warn!("bbb roam: recovery attempt timed out after {ROAM_ATTEMPT_TIMEOUT:?}");
          ROAM_DONE_FINISHED
        }
      };
      let _ = done_tx.send((attempt_id, outcome)).await;
    }));
  }

  pub(super) fn on_attempt_finished(&mut self, now: Instant, attempt_id: u64, outcome: u8) {
    // Ignore stale completions queued before `reset()` or from an older recovery attempt.
    if !self.reconnecting || attempt_id != self.attempt_id {
      return;
    }
    self.reconnecting = false;
    self.active_task = None;
    if outcome == ROAM_DONE_LOST {
      self.give_up = true;
      self.next_retry_at = None;
      return;
    }
    let wait_sec = reconnect_backoff_sec(self.attempt_cnt);
    self.next_retry_at = Some(now + Duration::from_secs(wait_sec));
  }
}

/// Tries the candidates already known for this peer: UDP punch first, then direct TCP.
///
/// Budgets are far larger than the bootstrap values because a session only reaches this
/// code when the network is already proven hostile (high RTT, heavy loss, or filtered UDP).
async fn recover_with_candidate(
  cand: &Rc<RefCell<RoamCand>>,
  key: ObfsKey,
  adder: &PathAdder,
) -> bool {
  let (srv_udp_li, tcp_sa_li) = {
    let c = cand.borrow();
    (c.srv_udp_li.clone(), c.tcp_sa_li.clone())
  };
  // UDP starts immediately; TCP joins after a short head start (Happy Eyeballs
  // style) instead of waiting for the whole 2.5 s punch budget to expire.
  let udp_fut = roam_obfs_udp(&srv_udp_li, key, ROAM_UDP_PUNCH_TIMEOUT);
  let tcp_fut = async {
    if tcp_sa_li.is_empty() {
      return pending::<Option<_>>().await;
    }
    sleep(ROAM_TCP_RACE_DELAY).await;
    dial_mux_tcp_any(&tcp_sa_li, key, ROAM_TCP_DIAL_TIMEOUT)
      .await
      .ok()
  };
  match select(udp_fut, tcp_fut).await {
    Either::Left(punched) => {
      if !punched.is_empty() && !adder.add_punched_path_li(punched).is_empty() {
        return true;
      }
      if !tcp_sa_li.is_empty()
        && let Ok(tcp_path) = dial_mux_tcp_any(&tcp_sa_li, key, ROAM_TCP_DIAL_TIMEOUT).await
      {
        return adder.add_punched_path(tcp_path).is_ok();
      }
      false
    }
    Either::Right(Some(tcp_path)) => adder.add_punched_path(tcp_path).is_ok(),
    Either::Right(None) => false,
  }
}
