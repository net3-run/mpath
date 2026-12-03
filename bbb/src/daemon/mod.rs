//! Per-user multi-session daemon: listeners, session registry and idle supervision.

mod exec_session;
mod ipc_handler;
mod pty_session;

use std::{
  cell::{Cell, RefCell},
  fs,
  future::pending,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  path::PathBuf,
  process,
  rc::Rc,
  time::{Duration, Instant},
};

use hio::{
  Either,
  chan::OneshotTx,
  net::current_net_core,
  rt::current_driver,
  select,
  signal::shutdown,
  spawn_local,
  sync::{AbortSource, AbortToken, Notify},
  time::{sleep, timeout},
  uds::UnixListener,
};
use ipc_handler::handle_ipc_conn;
use mpath_boot::{
  BootPortSpec, SERVER_GLARE_NONCE, SharedBootPool, bind_multi_lane_udp_pool, local_port_li,
  prepare_dual_stack_punch,
};
use mpath_hio::{HioMpMux, MuxSessionHandle, TcpListener};

use crate::{
  Error, Result,
  ipc::{
    PingProbe, SessionInfo, SessionMode, prepare_sock_dir, probe_daemon, remove_bound_socket,
    sock_file_id, write_daemon_pid,
  },
  pty::PtyReactor,
  status,
};

const SILENCE_DISCONNECT: Duration = Duration::from_secs(15);
const STUN_REFRESH_AGE: Duration = Duration::from_secs(300);
const DEFAULT_DGRAM_MAX: usize = 1150;
const HANDSHAKE_WAIT_MAX: Duration = Duration::from_secs(30);
const TCP_SIM_OPEN_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_PTY_DRAIN_BATCH: usize = 16;
/// Bounds daemon-side output queued for a lagging client; hitting it pauses the child pipe.
const MAX_TX_QUEUE_BYTE: usize = 4 * 1024 * 1024;
const IDLE_FALLBACK_TICK: Duration = Duration::from_secs(30);
/// The daemon row changes rarely, so refresh it slowly; clients refresh once per second.
const STATUS_PUBLISH_INTERVAL: Duration = Duration::from_secs(5);
/// Minimum cadence between host keepalive frames sent to an active peer.
const SERVER_KEEPALIVE: Duration = Duration::from_secs(1);
/// Payload-less application keepalive for exec sessions (no state to synchronize there).
const EXEC_KEEPALIVE: &[u8] = b"KA";
/// Outbound punch burst schedule; repeats long enough to survive a slow SSH ack.
const PUNCH_BURST_MS: [u64; 5] = [60, 140, 260, 420, 680];
/// Window for the synchronized-open server lanes.
const SYM_PUNCH_WINDOW: Duration = Duration::from_secs(3);

/// Startup configuration for the per-user multi-session `bbb --daemon`.
#[derive(Clone, Debug)]
pub struct DaemonCfg {
  pub sock_path: PathBuf,
  pub port_cnt: u16,
  pub daemon_idle_sec: u64,
  pub loopback_ip: Option<IpAddr>,
}

/// Information published once [`run_daemon`] has bound UDP/TCP/UDS listeners.
#[derive(Clone, Debug)]
pub struct DaemonReadyInfo {
  pub sock_path: PathBuf,
  pub udp_port_li: Vec<u16>,
  pub tcp_port: u16,
  pub pid: u32,
}

type AttachHandoff = (MuxSessionHandle, u64);

/// One live session in the daemon registry.
struct SessionEntry {
  uuid: [u8; 16],
  mode: SessionMode,
  created_unix: u64,
  /// Pending reattach handle swapped into the live PTY loop without touching the child process.
  attach_slot: Rc<RefCell<Option<AttachHandoff>>>,
  attach_notify: Rc<Notify>,
  /// Aborts the session loop without stopping the daemon.
  abort: AbortSource,
}

struct DaemonState {
  mux: Rc<HioMpMux>,
  boot_pool: RefCell<SharedBootPool>,
  loopback_ip: Option<IpAddr>,
  tcp_v4_port: u16,
  tcp_v6_port: u16,
  pty_reactor: PtyReactor,
  active_cnt: Cell<usize>,
  zero_since: Cell<Option<Instant>>,
  reg: RefCell<Vec<SessionEntry>>,
  stop: AbortSource,
  state_notify: Notify,
  sock_path: PathBuf,
  /// Identity of the bound socket file, so a late exit only unlinks its own socket.
  sock_id: Option<(u64, u64)>,
  start_unix: u64,
  idle_timeout_sec: u64,
}

impl DaemonState {
  /// Awaits either daemon shutdown or termination of one session.
  async fn wait_stop(&self, session: &AbortToken) {
    let _ = select(self.stop.aborted(), session.aborted()).await;
  }

  fn inc_session(&self) {
    self.active_cnt.set(self.active_cnt.get() + 1);
    self.zero_since.set(None);
    self.state_notify.notify_waiter_li();
    self.publish_status();
  }

  fn dec_session(&self) {
    let next = self.active_cnt.get().saturating_sub(1);
    self.active_cnt.set(next);
    if next == 0 {
      self.zero_since.set(Some(Instant::now()));
    }
    self.state_notify.notify_waiter_li();
    self.publish_status();
  }

  fn session_cnt(&self) -> usize {
    self.reg.borrow().len()
  }

  fn session_add(&self, entry: SessionEntry) {
    self.reg.borrow_mut().push(entry);
    // The registry is the published session count, so refresh the row for `--status`.
    self.publish_status();
  }

  fn session_remove(&self, uuid: [u8; 16]) {
    self.reg.borrow_mut().retain(|entry| entry.uuid != uuid);
  }

  fn session_list(&self) -> Vec<SessionInfo> {
    self
      .reg
      .borrow()
      .iter()
      .map(|entry| SessionInfo {
        uuid: entry.uuid,
        mode_tag: entry.mode.tag(),
        created_unix: entry.created_unix,
      })
      .collect()
  }

  fn session_mode(&self, uuid: [u8; 16]) -> Option<SessionMode> {
    self
      .reg
      .borrow()
      .iter()
      .find(|entry| entry.uuid == uuid)
      .map(|entry| entry.mode.clone())
  }

  /// Hands a freshly registered transport handle to an active PTY session loop.
  fn install_attach(&self, uuid: [u8; 16], handle: MuxSessionHandle, sid: u64) -> bool {
    let reg = self.reg.borrow();
    let Some(entry) = reg.iter().find(|entry| entry.uuid == uuid) else {
      return false;
    };
    if let Some((_, superseded_sid)) = entry.attach_slot.borrow_mut().replace((handle, sid)) {
      self.mux.unregister(superseded_sid);
    }
    entry.attach_notify.notify_one();
    true
  }

  fn session_kill(&self, uuid: [u8; 16]) -> bool {
    let reg = self.reg.borrow();
    let Some(entry) = reg.iter().find(|entry| entry.uuid == uuid) else {
      return false;
    };
    entry.abort.abort();
    true
  }

  /// Publishes the daemon row for `bbb --status`; failures are ignored by design.
  fn publish_status(&self) {
    status::publish(
      &self.sock_path,
      status::StatBody::Daemon(status::DaemonStat {
        pid: process::id(),
        start_unix: self.start_unix,
        sock_path: self.sock_path.to_string_lossy().into_owned(),
        udp_port_li: self.mux.udp_port_li(),
        tcp_port_li: [self.tcp_v4_port, self.tcp_v6_port]
          .into_iter()
          .filter(|port| *port != 0)
          .collect(),
        session_cnt: u32::try_from(self.session_cnt()).unwrap_or(u32::MAX),
        active_cnt: u32::try_from(self.active_cnt.get()).unwrap_or(u32::MAX),
        idle_timeout_sec: self.idle_timeout_sec,
      }),
    );
  }
}

/// Runs the shared per-user `bbb --daemon` inside the caller's `hio::Runtime`.
pub async fn run_daemon(
  cfg: DaemonCfg,
  ready_tx: Option<OneshotTx<DaemonReadyInfo>>,
) -> Result<()> {
  prepare_sock_dir(&cfg.sock_path)?;
  // A second `--daemon` must not unlink the socket of a live instance. Probe
  // first; only a stale or absent socket is safe to replace.
  match probe_daemon(&cfg.sock_path).await {
    PingProbe::Alive(pid) => {
      return Err(Error::Ipc(format!(
        "bbb daemon pid {pid} already owns {}",
        cfg.sock_path.display()
      )));
    }
    // A bound but unresponsive listener still owns the path; removing it would
    // orphan live sessions.
    PingProbe::Unresponsive => {
      return Err(Error::Ipc(format!(
        "socket {} is held by an unresponsive bbb daemon",
        cfg.sock_path.display()
      )));
    }
    PingProbe::Unreachable => {}
  }
  let _ = fs::remove_file(&cfg.sock_path);

  let (tcp_listener_li, tcp_v4_port, tcp_v6_port, tcp_port) =
    bind_tcp_listener_li(cfg.loopback_ip).await?;

  let pool = bind_multi_lane_udp_pool(
    false,
    usize::from(cfg.port_cnt).clamp(1, 8),
    cfg.loopback_ip,
  )?;
  let (all_udp_li, boot_pool) = if cfg.loopback_ip.is_none() {
    let prep = prepare_dual_stack_punch(pool, SERVER_GLARE_NONCE, None).await;
    let boot = SharedBootPool::from_prepared(&prep, tcp_v4_port, tcp_v6_port);
    let mut all = Vec::new();
    all.extend(prep.pub_v4_li);
    all.extend(prep.pub_v6_li);
    all.extend(prep.priv_v4_li);
    all.extend(prep.priv_v6_li);
    (all, boot)
  } else {
    let boot = SharedBootPool::from_parts(
      BootPortSpec {
        udp_v4_port_li: local_port_li(&pool.pub_v4_li),
        udp_v6_port_li: local_port_li(&pool.pub_v6_li),
        priv_v4_port_li: local_port_li(&pool.priv_v4_li),
        priv_v6_port_li: local_port_li(&pool.priv_v6_li),
        tcp_v4_port,
        tcp_v6_port,
      },
      Default::default(),
      Default::default(),
    );
    let mut all = Vec::new();
    all.extend(pool.pub_v4_li);
    all.extend(pool.pub_v6_li);
    all.extend(pool.priv_v4_li);
    all.extend(pool.priv_v6_li);
    (all, boot)
  };

  let mux = Rc::new(HioMpMux::new(all_udp_li, tcp_listener_li)?);
  let udp_port_li = mux.udp_port_li();

  let uds_listener = UnixListener::bind(current_net_core(), &cfg.sock_path)?;
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&cfg.sock_path, fs::Permissions::from_mode(0o600))?;
  }
  if let Err(err) = write_daemon_pid(&cfg.sock_path) {
    // The pid file only backs `bbb --restart`; a read-only runtime dir must not block sessions.
    log::warn!("bbb daemon pid file write failed: {err}");
  }
  let sock_id = sock_file_id(&cfg.sock_path);
  let pty_reactor = PtyReactor::new()?;
  let state = Rc::new(DaemonState {
    mux,
    boot_pool: RefCell::new(boot_pool),
    loopback_ip: cfg.loopback_ip,
    tcp_v4_port,
    tcp_v6_port,
    pty_reactor,
    active_cnt: Cell::new(0),
    zero_since: Cell::new(Some(Instant::now())),
    reg: RefCell::new(Vec::new()),
    stop: AbortSource::new(),
    state_notify: Notify::new(),
    sock_path: cfg.sock_path.clone(),
    sock_id,
    start_unix: status::unix_now(),
    idle_timeout_sec: cfg.daemon_idle_sec,
  });
  state.publish_status();

  if cfg.loopback_ip.is_none() {
    let st = Rc::clone(&state);
    spawn_local(async move {
      loop {
        if let Either::Left(()) = select(st.stop.aborted(), sleep(STUN_REFRESH_AGE)).await {
          break;
        }
        let (snap, local_net) = SharedBootPool::fetch_refresh().await;
        st.boot_pool.borrow_mut().apply_refresh(snap, local_net);
      }
    })
    .detach();
  }

  // Keep the daemon row fresh even while nothing changes in `active_cnt`.
  let stat_state = Rc::clone(&state);
  spawn_local(async move {
    loop {
      if let Either::Left(()) =
        select(stat_state.stop.aborted(), sleep(STATUS_PUBLISH_INTERVAL)).await
      {
        break;
      }
      stat_state.publish_status();
    }
  })
  .detach();

  if let Some(tx) = ready_tx {
    let _ = tx.send(DaemonReadyInfo {
      sock_path: cfg.sock_path.clone(),
      udp_port_li,
      tcp_port,
      pid: process::id(),
    });
  }

  let accept_state = Rc::clone(&state);
  let accept_task = spawn_local(async move {
    loop {
      let stream = match select(accept_state.stop.aborted(), uds_listener.accept()).await {
        Either::Left(()) | Either::Right(Err(_)) => break,
        Either::Right(Ok(s)) => s,
      };
      let conn_state = Rc::clone(&accept_state);
      spawn_local(async move {
        handle_ipc_conn(conn_state, stream).await;
      })
      .detach();
    }
  });

  let sig_stop = async {
    if shutdown(&*current_driver()).await.is_err() {
      pending::<()>().await;
    }
  };
  if cfg.daemon_idle_sec > 0 {
    let idle_dur = Duration::from_secs(cfg.daemon_idle_sec);
    let idle_wait = async {
      loop {
        if state.active_cnt.get() > 0 {
          state.state_notify.notified().await;
          continue;
        }
        let since = state.zero_since.get().unwrap_or_else(Instant::now);
        let elapsed = Instant::now().saturating_duration_since(since);
        if elapsed >= idle_dur {
          break;
        }
        let rem = idle_dur.saturating_sub(elapsed);
        let _ = timeout(rem, state.state_notify.notified()).await;
      }
    };
    let _ = select(sig_stop, idle_wait).await;
    state.stop.abort();
  } else {
    let _ = select(sig_stop, state.stop.aborted()).await;
    state.stop.abort();
  }

  let _ = accept_task.await;
  remove_bound_socket(&cfg.sock_path, state.sock_id);
  status::remove(&cfg.sock_path, process::id());
  Ok(())
}

async fn bind_tcp_listener_li(
  loopback_ip: Option<IpAddr>,
) -> Result<(Vec<TcpListener>, u16, u16, u16)> {
  let mut listener_li = Vec::new();
  if let Some(ip) = loopback_ip {
    let tcp_listener = TcpListener::bind(SocketAddr::new(ip, 0)).await?;
    let port = tcp_listener
      .local_addr()
      .to_socket_addr()
      .map_err(|_| Error::Ipc("tcp listener missing socket addr".into()))?
      .port();
    listener_li.push(tcp_listener);
    let (v4, v6) = if ip.is_ipv6() { (0, port) } else { (port, 0) };
    return Ok((listener_li, v4, v6, port));
  }
  let v4_listener =
    TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)).await?;
  let v4_port = v4_listener
    .local_addr()
    .to_socket_addr()
    .map_err(|_| Error::Ipc("tcp listener missing socket addr".into()))?
    .port();
  listener_li.push(v4_listener);
  let v6_port = if let Ok(v6_listener) =
    TcpListener::bind(SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0)).await
    && let Ok(sa) = v6_listener.local_addr().to_socket_addr()
  {
    let p = sa.port();
    listener_li.push(v6_listener);
    p
  } else {
    0
  };
  Ok((listener_li, v4_port, v6_port, v4_port))
}
