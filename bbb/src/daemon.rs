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

use bbb_term::{SspHost, UserAction, UserMsg};
use bytes::Bytes;
use mpath_boot::{
  BootPortSpec, SERVER_GLARE_NONCE, SharedBootPool, TcpPunchCand, bind_multi_lane_udp_pool,
  local_port_li, mux_daemon_spray, obfs_tcp_sim_open, prepare_dual_stack_punch, prepare_tcp_punch,
  run_mux_sym_server_punch,
};
use mpath_codec::{decode_exact, encode_to_vec};
use mpath_core::{MpConfig, StreamClass};
use mpath_obfs::ObfsKey;
use mpath_punch::DualStackProfile;
use mpath_qio::{MuxSessionHandle, QioMpMux, TcpListener};
use qio::{
  Either,
  chan::OneshotTx,
  net::current_net_core,
  rt::current_driver,
  select,
  signal::shutdown,
  spawn_local,
  sync::{AbortSource, Notify},
  time::{sleep, timeout},
  uds::{UnixListener, UnixStream},
};

use crate::{
  Error, Result,
  exec::{ExecEvent, ExecSession},
  ipc::{
    IpcReq, IpcResp, PingProbe, SessionMode, daemon_pid_path, prepare_sock_dir, probe_daemon,
    recv_ipc, send_ipc, write_daemon_pid,
  },
  proto::{ExecFrameDecoder, ExecStreamFrame},
  pty::{PtyEvent, PtyReactor, PtySession, PtySpec},
  status,
};

const SILENCE_DISCONNECT: Duration = Duration::from_secs(15);
const WATCH_TICK: Duration = Duration::from_millis(100);
const STUN_REFRESH_AGE: Duration = Duration::from_secs(300);
const DEFAULT_DGRAM_MAX: usize = 1150;
const HANDSHAKE_WAIT_MAX: Duration = Duration::from_secs(30);
const TCP_SIM_OPEN_TIMEOUT: Duration = Duration::from_secs(6);
const MAX_PTY_DRAIN_BATCH: usize = 16;
/// Pre-establish stdout/stderr budget: the peer has not opened the exec stream yet, so a chatty
/// command must not grow the shared daemon without bound.
const MAX_PRE_ESTABLISH_BUF: usize = 4 * 1024 * 1024;
const IDLE_FALLBACK_TICK: Duration = Duration::from_secs(30);
/// The daemon row changes rarely, so refresh it slowly; clients refresh once per second.
const STATUS_PUBLISH_INTERVAL: Duration = Duration::from_secs(5);
/// Peers judge liveness from inbound traffic, so an idle remote command must still produce
/// packets: without this, `bbb host sleep 60` looks like a dead path after two seconds.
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

struct DaemonState {
  mux: Rc<QioMpMux>,
  boot_pool: RefCell<SharedBootPool>,
  loopback_ip: Option<IpAddr>,
  tcp_v4_port: u16,
  tcp_v6_port: u16,
  pty_reactor: PtyReactor,
  active_cnt: Cell<usize>,
  zero_since: Cell<Option<Instant>>,
  stop: AbortSource,
  state_notify: Notify,
  sock_path: PathBuf,
  start_unix: u64,
  idle_timeout_sec: u64,
}

impl DaemonState {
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
        session_cnt: u32::try_from(self.mux.session_cnt()).unwrap_or(u32::MAX),
        active_cnt: u32::try_from(self.active_cnt.get()).unwrap_or(u32::MAX),
        idle_timeout_sec: self.idle_timeout_sec,
      }),
    );
  }
}

/// Runs the shared per-user `bbb --daemon` inside the caller's `qio::Runtime`.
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

  let mut tcp_listener_li = Vec::new();
  let (tcp_v4_port, tcp_v6_port, tcp_port) = if let Some(ip) = cfg.loopback_ip {
    let tcp_listener = TcpListener::bind(SocketAddr::new(ip, 0)).await?;
    let port = tcp_listener
      .local_addr()
      .to_socket_addr()
      .map_err(|_| Error::Ipc("tcp listener missing socket addr".into()))?
      .port();
    tcp_listener_li.push(tcp_listener);
    if ip.is_ipv6() {
      (0, port, port)
    } else {
      (port, 0, port)
    }
  } else {
    let v4_listener =
      TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)).await?;
    let v4_port = v4_listener
      .local_addr()
      .to_socket_addr()
      .map_err(|_| Error::Ipc("tcp listener missing socket addr".into()))?
      .port();
    tcp_listener_li.push(v4_listener);
    let v6_port = if let Ok(v6_listener) =
      TcpListener::bind(SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0)).await
      && let Ok(sa) = v6_listener.local_addr().to_socket_addr()
    {
      let p = sa.port();
      tcp_listener_li.push(v6_listener);
      p
    } else {
      0
    };
    (v4_port, v6_port, v4_port)
  };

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
    let p4 = local_port_li(&pool.pub_v4_li);
    let p6 = local_port_li(&pool.pub_v6_li);
    let r4 = local_port_li(&pool.priv_v4_li);
    let r6 = local_port_li(&pool.priv_v6_li);
    let boot = SharedBootPool::from_parts(
      BootPortSpec {
        udp_v4_port_li: p4,
        udp_v6_port_li: p6,
        priv_v4_port_li: r4,
        priv_v6_port_li: r6,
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

  let mux = Rc::new(QioMpMux::new(all_udp_li, tcp_listener_li)?);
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
    stop: AbortSource::new(),
    state_notify: Notify::new(),
    sock_path: cfg.sock_path.clone(),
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
  let _ = fs::remove_file(&cfg.sock_path);
  let _ = fs::remove_file(daemon_pid_path(&cfg.sock_path));
  status::remove(&cfg.sock_path, process::id());
  Ok(())
}

async fn handle_ipc_conn(state: Rc<DaemonState>, mut stream: UnixStream) {
  let pid = process::id();
  loop {
    let Ok(req) = recv_ipc::<IpcReq>(&mut stream).await else {
      return;
    };
    match req {
      IpcReq::Ping => {
        if send_ipc(&mut stream, &IpcResp::Pong { pid }).await.is_err() {
          return;
        }
      }
      IpcReq::CreateSession {
        uuid,
        mode,
        idle_timeout_sec,
        peer_visible_ip,
        client_prof_byte_li,
        rebootstrap,
      } => {
        let resp = create_daemon_session(
          &state,
          uuid,
          mode,
          idle_timeout_sec,
          peer_visible_ip,
          &client_prof_byte_li,
          rebootstrap,
        );
        if send_ipc(&mut stream, &resp).await.is_err() {
          return;
        }
      }
      IpcReq::TcpPunch {
        uuid,
        peer_visible_ip,
        client_cand_byte_li,
      } => {
        let resp = handle_ipc_tcp_punch(&state, uuid, peer_visible_ip, &client_cand_byte_li).await;
        if send_ipc(&mut stream, &resp).await.is_err() {
          return;
        }
      }
    }
  }
}

async fn handle_ipc_tcp_punch(
  state: &Rc<DaemonState>,
  uuid: [u8; 16],
  peer_visible_ip: Option<IpAddr>,
  client_cand_raw: &[u8],
) -> IpcResp {
  let cli_cand: TcpPunchCand = match decode_exact(client_cand_raw) {
    Ok(c) => c,
    Err(err) => {
      return IpcResp::TcpPunchReady {
        ok: false,
        err_msg: err.to_string(),
        server_cand_byte_li: Vec::new(),
      };
    }
  };
  let key = ObfsKey::from_uuid(uuid);
  let sid = key.session_id();
  let peer_ip = peer_visible_ip
    .or(state.loopback_ip)
    .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
  let prep = prepare_tcp_punch(peer_ip, SERVER_GLARE_NONCE).await;
  let server_cand_byte_li = encode_to_vec(&prep.cand, 256).unwrap_or_default();

  let mux = Rc::clone(&state.mux);
  let local_bind = prep.local_bind;
  let remote_li = cli_cand.addr_li;
  spawn_local(async move {
    if let Ok((tcp, ..)) =
      obfs_tcp_sim_open(local_bind, &remote_li, key, false, TCP_SIM_OPEN_TIMEOUT).await
    {
      let _ = mux.attach_tcp_link(sid, tcp);
    }
  })
  .detach();

  IpcResp::TcpPunchReady {
    ok: true,
    err_msg: String::new(),
    server_cand_byte_li,
  }
}

/// Fires the outbound punch bursts and synchronized-open server lanes for one peer profile.
///
/// Runs for both the initial bootstrap and a roaming re-bootstrap, so a client that moved
/// networks gets the daemon punching toward its new addresses within one control round trip.
fn respray_punch(
  state: &Rc<DaemonState>,
  key: ObfsKey,
  sid: u64,
  server_prof: &DualStackProfile,
  client_prof_raw: &[u8],
) {
  let Ok(cli_prof) = decode_exact::<DualStackProfile>(client_prof_raw) else {
    return;
  };
  mux_daemon_spray(&state.mux, sid, server_prof, &cli_prof);
  let spray_state = Rc::clone(state);
  let srv_p = server_prof.clone();
  let cli_p = cli_prof.clone();
  spawn_local(async move {
    // Repeat outbound punch bursts briefly so NAT pinholes stay open across ProxyJump SSH ack latency.
    for delay_ms in PUNCH_BURST_MS {
      if let Either::Left(()) = select(
        spray_state.stop.aborted(),
        sleep(Duration::from_millis(delay_ms)),
      )
      .await
      {
        break;
      }
      if !spray_state.mux.is_session_pending(sid) {
        break;
      }
      mux_daemon_spray(&spray_state.mux, sid, &srv_p, &cli_p);
    }
  })
  .detach();

  let mux_sym = Rc::clone(&state.mux);
  let srv_sym = server_prof.clone();
  spawn_local(async move {
    run_mux_sym_server_punch(&mux_sym, key, &srv_sym, &cli_prof, SYM_PUNCH_WINDOW).await;
  })
  .detach();
}

fn create_daemon_session(
  state: &Rc<DaemonState>,
  uuid: [u8; 16],
  mode: SessionMode,
  idle_timeout_sec: u64,
  peer_visible_ip: Option<IpAddr>,
  client_prof_raw: &[u8],
  rebootstrap: bool,
) -> IpcResp {
  let key = ObfsKey::from_uuid(uuid);
  let sid = key.session_id();
  let server_prof = {
    let bp = state.boot_pool.borrow();
    bp.build_profile(SERVER_GLARE_NONCE, peer_visible_ip.or(state.loopback_ip))
  };
  let server_prof_byte_li = encode_to_vec(&server_prof, 256).unwrap_or_default();

  // A re-bootstrap from a roaming client reuses the live session: the peer keeps its PTY and
  // stream state, and only needs fresh punch lanes toward its new addresses.
  if state.mux.has_session(sid) {
    respray_punch(state, key, sid, &server_prof, client_prof_raw);
    return IpcResp::SessionCreated {
      ok: true,
      err_msg: String::new(),
      server_prof_byte_li,
      tcp_v4_port: state.tcp_v4_port,
      tcp_v6_port: state.tcp_v6_port,
      recreated: false,
    };
  }

  let mp_cfg = MpConfig {
    // Heartbeat/timeout policy is governed explicitly at the `bbb` session layer.
    idle_timeout: Duration::ZERO,
    ..Default::default()
  };
  let handle = match state.mux.register(key, mp_cfg) {
    Ok(h) => h,
    Err(err) => {
      return IpcResp::SessionCreated {
        ok: false,
        err_msg: err.to_string(),
        server_prof_byte_li: Vec::new(),
        tcp_v4_port: 0,
        tcp_v6_port: 0,
        recreated: false,
      };
    }
  };

  respray_punch(state, key, sid, &server_prof, client_prof_raw);
  state.inc_session();
  let st = Rc::clone(state);
  match mode {
    SessionMode::Pty {
      col_cnt,
      row_cnt,
      cmd_li,
    } => {
      let spec = PtySpec {
        col_cnt: col_cnt.max(1),
        row_cnt: row_cnt.max(1),
        term: "xterm-256color",
        cmd_li: &cmd_li,
      };
      match state.pty_reactor.spawn(&spec) {
        Ok(pty) => {
          spawn_local(async move {
            run_pty_session(
              Rc::clone(&st),
              handle,
              pty,
              col_cnt,
              row_cnt,
              idle_timeout_sec,
            )
            .await;
            st.mux.unregister(sid);
            st.dec_session();
          })
          .detach();
        }
        Err(err) => {
          state.mux.unregister(sid);
          state.dec_session();
          return IpcResp::SessionCreated {
            ok: false,
            err_msg: err.to_string(),
            server_prof_byte_li: Vec::new(),
            tcp_v4_port: 0,
            tcp_v6_port: 0,
            recreated: false,
          };
        }
      }
    }
    SessionMode::Exec { cmd_li } => match ExecSession::spawn(&cmd_li) {
      Ok(exec) => {
        spawn_local(async move {
          run_exec_session(Rc::clone(&st), handle, exec, idle_timeout_sec).await;
          st.mux.unregister(sid);
          st.dec_session();
        })
        .detach();
      }
      Err(err) => {
        state.mux.unregister(sid);
        state.dec_session();
        return IpcResp::SessionCreated {
          ok: false,
          err_msg: err.to_string(),
          server_prof_byte_li: Vec::new(),
          tcp_v4_port: 0,
          tcp_v6_port: 0,
          recreated: false,
        };
      }
    },
  }

  IpcResp::SessionCreated {
    ok: true,
    err_msg: String::new(),
    server_prof_byte_li,
    tcp_v4_port: state.tcp_v4_port,
    tcp_v6_port: state.tcp_v6_port,
    // A re-bootstrap that had to register a new session invalidates the peer's old paths.
    recreated: rebootstrap,
  }
}

async fn run_pty_session(
  state: Rc<DaemonState>,
  handle: MuxSessionHandle,
  mut pty: PtySession,
  col_cnt: u16,
  row_cnt: u16,
  idle_timeout_sec: u64,
) {
  let mut host = SspHost::new(col_cnt.max(1), row_cnt.max(1));
  let mut frame_li = Vec::new();
  let started_at = Instant::now();
  let mut last_contact = started_at;
  let mut last_ka = started_at;
  let mut exit_at: Option<Instant> = None;
  let mut exit_force_pending = false;
  let mut established_exit_at: Option<Instant> = None;
  let mut pty_done = false;

  loop {
    if state.stop.is_aborted() {
      pty.terminate();
      break;
    }

    let now = Instant::now();
    last_contact = last_contact.max(handle.last_recv_at());
    let silence = now.saturating_duration_since(last_contact);
    if idle_timeout_sec > 0 && silence >= Duration::from_secs(idle_timeout_sec) {
      log::info!(
        "bbb pty session timed out after {}s without contact",
        silence.as_secs()
      );
      pty.terminate();
      break;
    }
    if exit_at.is_some() {
      if handle.is_established() {
        let est_ex = *established_exit_at.get_or_insert(now);
        if now.saturating_duration_since(est_ex) >= Duration::from_millis(800) {
          break;
        }
      } else if now.saturating_duration_since(started_at) >= HANDSHAKE_WAIT_MAX {
        break;
      }
    }

    let disconnected = silence > SILENCE_DISCONNECT;
    let wait_dur = if let Some(_ex) = exit_at {
      if handle.is_established() {
        let est_ex = *established_exit_at.get_or_insert(now);
        Duration::from_millis(800)
          .saturating_sub(now.saturating_duration_since(est_ex))
          .max(Duration::from_millis(1))
      } else {
        HANDSHAKE_WAIT_MAX
          .saturating_sub(now.saturating_duration_since(started_at))
          .max(Duration::from_millis(1))
      }
    } else if !disconnected && let Some(flush_at) = host.next_flush_at() {
      flush_at
        .saturating_duration_since(now)
        .max(Duration::from_millis(1))
    } else if idle_timeout_sec > 0 {
      Duration::from_secs(idle_timeout_sec)
        .saturating_sub(silence)
        .max(Duration::from_millis(1))
    } else {
      IDLE_FALLBACK_TICK
    };

    if pty_done {
      if let Ok(ev) = timeout(
        wait_dur,
        select(state.stop.aborted(), handle.recv_datagram()),
      )
      .await
      {
        match ev {
          Either::Left(()) => {
            pty.terminate();
            break;
          }
          Either::Right(Some(raw)) => {
            last_contact = Instant::now();
            dispatch_user_dgram(&raw, &mut host, &mut pty);
          }
          Either::Right(None) => break,
        }
      }
    } else {
      let dgram_fut = handle.recv_datagram();
      let pty_fut = pty.recv();
      let combined = select(state.stop.aborted(), select(dgram_fut, pty_fut));
      if let Ok(ev) = timeout(wait_dur, combined).await {
        match ev {
          Either::Left(()) => {
            pty.terminate();
            break;
          }
          Either::Right(Either::Left(Some(raw))) => {
            last_contact = Instant::now();
            dispatch_user_dgram(&raw, &mut host, &mut pty);
          }
          Either::Right(Either::Left(None)) => break,
          Either::Right(Either::Right(Some(PtyEvent::Output(bytes)))) => {
            let reply = host.push_pty_bytes(&bytes, Instant::now());
            if !reply.is_empty() {
              let _ = pty.write(&reply);
            }
            for _ in 0..MAX_PTY_DRAIN_BATCH {
              let Some(more) = pty.try_recv() else {
                break;
              };
              match more {
                PtyEvent::Output(b) => {
                  let rep = host.push_pty_bytes(&b, Instant::now());
                  if !rep.is_empty() {
                    let _ = pty.write(&rep);
                  }
                }
                PtyEvent::Exit(code) => {
                  host.mark_exit(code, Instant::now());
                  exit_at = Some(Instant::now());
                  exit_force_pending = true;
                  pty_done = true;
                  break;
                }
              }
            }
          }
          Either::Right(Either::Right(Some(PtyEvent::Exit(code)))) => {
            host.mark_exit(code, Instant::now());
            exit_at = Some(Instant::now());
            exit_force_pending = true;
            pty_done = true;
          }
          Either::Right(Either::Right(None)) => {
            pty_done = true;
            if exit_at.is_none() {
              host.mark_exit(0, Instant::now());
              exit_at = Some(Instant::now());
              exit_force_pending = true;
            }
          }
        }
      }
    }

    let now = Instant::now();
    last_contact = last_contact.max(handle.last_recv_at());
    if now.saturating_duration_since(last_contact) <= SILENCE_DISCONNECT {
      let ka_due = now.saturating_duration_since(last_ka) >= SERVER_KEEPALIVE;
      if ka_due {
        last_ka = now;
      }
      let force = exit_force_pending || ka_due;
      exit_force_pending = false;
      let st = handle.stats();
      let bw = if st.delivery_rate_bps > 0 {
        st.delivery_rate_bps
      } else {
        st.pacing_rate_bps / 2
      };
      let rtt_us = u64::try_from(st.srtt.as_micros()).unwrap_or(u64::MAX);
      host.poll_frame_into(&mut frame_li, now, DEFAULT_DGRAM_MAX, force, bw, rtt_us);
      for frag in frame_li.drain(..) {
        let _ = handle.try_send_datagram(frag);
      }
    }
  }
  let _ = handle.close().await;
}

fn dispatch_user_dgram(raw: &[u8], host: &mut SspHost, pty: &mut PtySession) {
  if let Ok(msg) = decode_exact::<UserMsg>(raw) {
    // Keystrokes decoded from one user datagram belong to the same tick: coalesce the run of
    // `Input` actions into one PTY write (the path may have queued hundreds of them) while
    // flushing before every `Resize` so event order is preserved.
    let mut input = [0u8; 512];
    let mut input_len = 0usize;
    for act in host.on_user_msg(&msg, Instant::now()) {
      match act {
        UserAction::Input(bytes) => {
          for chunk in bytes.chunks(input.len()) {
            if input_len + chunk.len() > input.len() {
              let _ = pty.write(&input[..input_len]);
              input_len = 0;
            }
            input[input_len..input_len + chunk.len()].copy_from_slice(chunk);
            input_len += chunk.len();
          }
        }
        UserAction::Resize { col_cnt, row_cnt } => {
          if input_len > 0 {
            let _ = pty.write(&input[..input_len]);
            input_len = 0;
          }
          let _ = pty.resize(col_cnt, row_cnt);
        }
      }
    }
    if input_len > 0 {
      let _ = pty.write(&input[..input_len]);
    }
  }
}

async fn drain_exec_peer_close(handle: &MuxSessionHandle, max_wait: Duration) {
  let deadline = Instant::now() + max_wait;
  loop {
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() {
      break;
    }
    match timeout(rem, handle.recv()).await {
      Ok(Some(_)) => {}
      Ok(None) | Err(_) => break,
    }
  }
}

/// Buffers one exec frame until the peer opens its stream, dropping non-terminal frames past
/// [`MAX_PRE_ESTABLISH_BUF`] and flagging the truncation once.
fn push_buffered_frame(
  buffered_li: &mut Vec<(Bytes, bool)>,
  buffered_byte_cnt: &mut usize,
  payload: Bytes,
  fin: bool,
  truncated: &mut bool,
) {
  if !fin && buffered_byte_cnt.saturating_add(payload.len()) > MAX_PRE_ESTABLISH_BUF {
    *truncated = true;
    return;
  }
  *buffered_byte_cnt = buffered_byte_cnt.saturating_add(payload.len());
  buffered_li.push((payload, fin));
}

async fn run_exec_session(
  state: Rc<DaemonState>,
  handle: MuxSessionHandle,
  mut exec: ExecSession,
  idle_timeout_sec: u64,
) {
  let started_at = Instant::now();
  let mut last_contact = started_at;
  let mut last_ka = started_at;
  let mut out_stream: Option<u32> = None;
  let mut buffered_li: Vec<(Bytes, bool)> = Vec::new();
  let mut buffered_byte_cnt = 0usize;
  let mut buffered_truncated = false;
  let mut rx_decoder = ExecFrameDecoder::default();
  let mut exit_code_opt: Option<i32> = None;
  let mut exec_done = false;

  // Wait for peer session establishment even if short-lived command already exited.
  loop {
    if state.stop.is_aborted() {
      exec.terminate();
      break;
    }

    if out_stream.is_none()
      && handle
        .wait_established(Duration::from_millis(5))
        .await
        .is_ok()
      && let Ok(sid) = handle.open_stream(StreamClass::Highspeed, true).await
    {
      out_stream = Some(sid);
      if buffered_truncated {
        let notice = ExecStreamFrame::Stderr(Bytes::from_static(
          b"bbb: output produced before the session was established was truncated\n",
        ))
        .encode_bytes();
        let _ = handle.send(sid, notice, false).await;
      }
      for (payload, fin) in buffered_li.drain(..) {
        let _ = handle.send(sid, payload, fin).await;
      }
      buffered_byte_cnt = 0;
      if exit_code_opt.is_some() {
        drain_exec_peer_close(&handle, Duration::from_millis(3000)).await;
        break;
      }
    }

    let now = Instant::now();
    last_contact = last_contact.max(handle.last_recv_at());
    // A command that produces no output still needs outbound packets: the peer measures
    // connection liveness from inbound traffic alone.
    if now.saturating_duration_since(last_ka) >= SERVER_KEEPALIVE {
      last_ka = now;
      let _ = handle.try_send_datagram(Bytes::from_static(EXEC_KEEPALIVE));
    }
    let silence = now.saturating_duration_since(last_contact);
    if idle_timeout_sec > 0 && silence >= Duration::from_secs(idle_timeout_sec) {
      exec.terminate();
      break;
    }

    let wait_dur = if exec_done && out_stream.is_none() {
      HANDSHAKE_WAIT_MAX
        .saturating_sub(now.saturating_duration_since(started_at))
        .max(Duration::from_millis(1))
    } else if idle_timeout_sec > 0 {
      Duration::from_secs(idle_timeout_sec)
        .saturating_sub(silence)
        .max(Duration::from_millis(1))
    } else {
      IDLE_FALLBACK_TICK
    };

    let stream_fut = handle.recv();
    let dgram_fut = handle.recv_datagram();
    let net_fut = select(stream_fut, dgram_fut);

    let net_evt = if exec_done {
      if out_stream.is_none() {
        if now.saturating_duration_since(started_at) >= HANDSHAKE_WAIT_MAX {
          break;
        }
        // `wait_established` fails fast once the handshake is rejected, so pair it with a
        // real sleep (cancellable by `state.stop`) to prevent spinning at 100% CPU.
        let step = wait_dur.min(WATCH_TICK);
        let _ = handle.wait_established(step).await;
        if let Either::Left(()) = select(state.stop.aborted(), sleep(step)).await {
          exec.terminate();
          break;
        }
        continue;
      }
      if exit_code_opt.is_some() {
        drain_exec_peer_close(&handle, Duration::from_millis(3000)).await;
        break;
      }
      match timeout(wait_dur, select(state.stop.aborted(), net_fut)).await {
        Ok(Either::Left(())) => {
          exec.terminate();
          break;
        }
        Ok(Either::Right(ev)) => Some(ev),
        Err(_) => None,
      }
    } else {
      match timeout(
        wait_dur,
        select(state.stop.aborted(), select(exec.recv(), net_fut)),
      )
      .await
      {
        Ok(Either::Left(())) => {
          exec.terminate();
          break;
        }
        Ok(Either::Right(Either::Left(Some(ExecEvent::Stdout(b))))) => {
          let payload = ExecStreamFrame::Stdout(b).encode_bytes();
          if let Some(sid) = out_stream {
            let _ = handle.send(sid, payload, false).await;
          } else {
            push_buffered_frame(
              &mut buffered_li,
              &mut buffered_byte_cnt,
              payload,
              false,
              &mut buffered_truncated,
            );
          }
          None
        }
        Ok(Either::Right(Either::Left(Some(ExecEvent::Stderr(b))))) => {
          let payload = ExecStreamFrame::Stderr(b).encode_bytes();
          if let Some(sid) = out_stream {
            let _ = handle.send(sid, payload, false).await;
          } else {
            push_buffered_frame(
              &mut buffered_li,
              &mut buffered_byte_cnt,
              payload,
              false,
              &mut buffered_truncated,
            );
          }
          None
        }
        Ok(Either::Right(Either::Left(Some(ExecEvent::Exit(code))))) => {
          exit_code_opt = Some(code);
          exec_done = true;
          let payload = ExecStreamFrame::Exit(code).encode_bytes();
          if let Some(sid) = out_stream {
            let _ = handle.send(sid, payload, true).await;
            drain_exec_peer_close(&handle, Duration::from_millis(3000)).await;
            break;
          }
          push_buffered_frame(
            &mut buffered_li,
            &mut buffered_byte_cnt,
            payload,
            true,
            &mut buffered_truncated,
          );
          None
        }
        Ok(Either::Right(Either::Left(None))) => {
          exec_done = true;
          if exit_code_opt.is_none() {
            exit_code_opt = Some(1);
            let payload = ExecStreamFrame::Exit(1).encode_bytes();
            if let Some(sid) = out_stream {
              let _ = handle.send(sid, payload, true).await;
              drain_exec_peer_close(&handle, Duration::from_millis(3000)).await;
              break;
            }
            push_buffered_frame(
              &mut buffered_li,
              &mut buffered_byte_cnt,
              payload,
              true,
              &mut buffered_truncated,
            );
          }
          None
        }
        Ok(Either::Right(Either::Right(ev))) => Some(ev),
        Err(_) => None,
      }
    };

    match net_evt {
      Some(Either::Left(Some(chunk))) => {
        last_contact = Instant::now();
        rx_decoder.push(&chunk.data);
        while let Ok(Some(frame)) = rx_decoder.next_frame() {
          match frame {
            ExecStreamFrame::Stdin(b) => {
              let _ = exec.write_stdin(&b);
            }
            ExecStreamFrame::StdinEof => exec.close_stdin(),
            _ => {}
          }
        }
      }
      Some(Either::Left(None)) => break,
      Some(Either::Right(Some(_hb))) => {
        last_contact = Instant::now();
        // Answer every client heartbeat so the peer's inbound clock keeps advancing.
        let _ = handle.try_send_datagram(Bytes::from_static(EXEC_KEEPALIVE));
        last_ka = Instant::now();
      }
      Some(Either::Right(None)) => break,
      None => {}
    }
  }
  let _ = handle.close().await;
}
