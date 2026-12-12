use std::{
  cell::{Cell, RefCell},
  time::Duration,
};

use hio::{
  chan::{AsyncRx, AsyncTx, spsc},
  spawn_local,
};

use crate::{
  error::{Error, Result},
  service::{PubIpCfg, PubIpService, PubIpSnapshot},
};

/// Cross-core SPSC sender publishing [`PubIpSnapshot`] updates from Core 0.
pub type ReplicaTx = AsyncTx<spsc::Seg<PubIpSnapshot>>;
/// Cross-core SPSC receiver consuming [`PubIpSnapshot`] updates on worker cores.
pub type ReplicaRx = AsyncRx<spsc::Seg<PubIpSnapshot>>;

/// Creates a lock-free zero-atomic SPSC snapshot replication channel.
#[must_use]
pub fn replica_channel() -> (ReplicaTx, ReplicaRx) {
  spsc::unbounded_async()
}

thread_local! {
  static DEFAULT_SERVICE: RefCell<Option<PubIpService>> = const { RefCell::new(None) };
  static REPLICA_SNAP: Cell<Option<PubIpSnapshot>> = const { Cell::new(None) };
}

/// Installs `svc` as the thread-local singleton [`PubIpService`] for the current `hio` core.
pub fn install_default(svc: PubIpService) {
  DEFAULT_SERVICE.with(|slot| {
    *slot.borrow_mut() = Some(svc);
  });
}

/// Starts a [`PubIpService`] on the active `hio` runtime if none is installed yet.
pub fn ensure_started(cfg: PubIpCfg) -> PubIpService {
  if let Some(existing) = DEFAULT_SERVICE.with(|slot| slot.borrow().clone()) {
    return existing;
  }
  let svc = PubIpService::start(cfg);
  install_default(svc.clone());
  svc
}

/// Clears and stops any installed thread-local [`PubIpService`] and replica snapshot.
pub fn clear_default() {
  DEFAULT_SERVICE.with(|slot| {
    if let Some(svc) = slot.borrow_mut().take() {
      svc.stop();
    }
  });
  REPLICA_SNAP.with(|slot| slot.set(None));
}

/// Returns the latest cached [`PubIpSnapshot`] on the current core (from local service
/// or cross-core SPSC replica), without blocking or allocating.
#[must_use]
pub fn current() -> Option<PubIpSnapshot> {
  if let Some(snap) =
    DEFAULT_SERVICE.with(|slot| slot.borrow().as_ref().map(PubIpService::snapshot))
  {
    return Some(snap);
  }
  REPLICA_SNAP.with(Cell::get)
}

/// Waits up to `timeout` for the thread-local service to complete its first probe,
/// returning an immediate snapshot if already ready or if a replica snapshot exists.
pub async fn wait_ready(timeout: Duration) -> Result<PubIpSnapshot> {
  if let Some(svc) = DEFAULT_SERVICE.with(|slot| slot.borrow().clone()) {
    return svc.wait_ready(timeout).await;
  }
  if let Some(snap) = REPLICA_SNAP.with(Cell::get) {
    return Ok(snap);
  }
  Err(Error::NoPublicIp)
}

/// Triggers an immediate probe on the installed service (or runs an ephemeral one-shot probe).
pub async fn refresh_now() -> Result<PubIpSnapshot> {
  if let Some(svc) = DEFAULT_SERVICE.with(|slot| slot.borrow().clone()) {
    return Ok(svc.probe_once().await);
  }
  let oneshot = PubIpService::new(PubIpCfg::default());
  Ok(oneshot.probe_once().await)
}

/// Spawns a lightweight listener on a secondary `hio` worker core that mirrors
/// snapshots pushed by Core 0 over an SPSC channel (zero atomics, zero locks).
pub fn spawn_replica_listener(mut rx: ReplicaRx) {
  spawn_local(async move {
    loop {
      let Ok(snap) = rx.recv().await else {
        break;
      };
      REPLICA_SNAP.with(|slot| slot.set(Some(snap)));
    }
  })
  .detach();
}
