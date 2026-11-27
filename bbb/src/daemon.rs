use std::{
  cell::{Cell, RefCell},
  fs,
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
use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_core::{MpConfig, StreamClass};
use mpath_obfs::ObfsKey;
use mpath_punch::DualStackProfile;
use mpath_qio::{MuxSessionHandle, QioMpMux, TcpListener};
use qio::{
  Either,
  chan::OneshotTx,
  net::current_net_core,
  select, spawn_local,
  sync::{AbortSource, Notify},
  time::{sleep, timeout},
  uds::{UnixListener, UnixStream},
};

use crate::{
  Error, Result,
  exec::{ExecEvent, ExecSession},
  ipc::{IpcReq, IpcResp, SessionMode, daemon_lock_path, prepare_sock_dir, recv_ipc, send_ipc},
  proto::{ExecFrameDecoder, ExecStreamFrame},
  pty::{PtyEvent, PtyReactor, PtySession, PtySpec},
};

const COALESCE_TICK: Duration = Duration::from_millis(8);
const SILENCE_DISCONNECT: Duration = Duration::from_secs(15);
const WATCH_TICK: Duration = Duration::from_millis(100);
const STUN_REFRESH_AGE: Duration = Duration::from_secs(300);
const DEFAULT_DGRAM_MAX: usize = 1150;
const HANDSHAKE_WAIT_MAX: Duration = Duration::from_secs(30);
const TCP_SIM_OPEN_TIMEOUT: Duration = Duration::from_secs(6);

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
}

impl DaemonState {
  fn inc_session(&self) {
    self.active_cnt.set(self.active_cnt.get() + 1);
    self.zero_since.set(None);
    self.state_notify.notify_waiter_li();
  }

  fn dec_session(&self) {
    let next = self.active_cnt.get().saturating_sub(1);
    self.active_cnt.set(next);
    if next == 0 {
      self.zero_since.set(Some(Instant::now()));
    }
    self.state_notify.notify_waiter_li();
  }
}

/// Runs the shared per-user `bbb --daemon` inside the caller's `qio::Runtime`.
pub async fn run_daemon(
  cfg: DaemonCfg,
  ready_tx: Option<OneshotTx<DaemonReadyInfo>>,
) -> Result<()> {
  prepare_sock_dir(&cfg.sock_path)?;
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
  let (all_udp_li, pub_v4_port_li, pub_v6_port_li, priv_v4_port_li, priv_v6_port_li, boot_pool) =
    if cfg.loopback_ip.is_none() {
      let prep = prepare_dual_stack_punch(pool, SERVER_GLARE_NONCE, None).await;
      let boot = SharedBootPool::from_prepared(&prep, tcp_v4_port, tcp_v6_port);
      let p4 = local_port_li(&prep.pub_v4_li);
      let p6 = local_port_li(&prep.pub_v6_li);
      let r4 = local_port_li(&prep.priv_v4_li);
      let r6 = local_port_li(&prep.priv_v6_li);
      let mut all = Vec::new();
      all.extend(prep.pub_v4_li);
      all.extend(prep.pub_v6_li);
      all.extend(prep.priv_v4_li);
      all.extend(prep.priv_v6_li);
      (all, p4, p6, r4, r6, boot)
    } else {
      let p4 = local_port_li(&pool.pub_v4_li);
      let p6 = local_port_li(&pool.pub_v6_li);
      let r4 = local_port_li(&pool.priv_v4_li);
      let r6 = local_port_li(&pool.priv_v6_li);
      let boot = SharedBootPool::from_parts(
        BootPortSpec {
          udp_v4_port_li: p4.clone(),
          udp_v6_port_li: p6.clone(),
          priv_v4_port_li: r4.clone(),
          priv_v6_port_li: r6.clone(),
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
      (all, p4, p6, r4, r6, boot)
    };

  let mux = Rc::new(QioMpMux::new(all_udp_li, tcp_listener_li)?);
  let udp_port_li = mux.udp_port_li();

  let uds_listener = UnixListener::bind(current_net_core(), &cfg.sock_path)?;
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
  });

  if cfg.loopback_ip.is_none() {
    let st = Rc::clone(&state);
    spawn_local(async move {
      loop {
        if let Either::Left(()) = select(st.stop.aborted(), sleep(STUN_REFRESH_AGE)).await {
          break;
        }
        let fresh = SharedBootPool::new(BootPortSpec {
          udp_v4_port_li: pub_v4_port_li.clone(),
          udp_v6_port_li: pub_v6_port_li.clone(),
          priv_v4_port_li: priv_v4_port_li.clone(),
          priv_v6_port_li: priv_v6_port_li.clone(),
          tcp_v4_port,
          tcp_v6_port,
        })
        .await;
        *st.boot_pool.borrow_mut() = fresh;
      }
    })
    .detach();
  }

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

  if cfg.daemon_idle_sec > 0 {
    let idle_dur = Duration::from_secs(cfg.daemon_idle_sec);
    loop {
      if state.active_cnt.get() == 0
        && let Some(since) = state.zero_since.get()
        && Instant::now().saturating_duration_since(since) >= idle_dur
      {
        break;
      }
      let _ = timeout(WATCH_TICK, state.state_notify.notified()).await;
    }
    state.stop.abort();
  } else {
    state.stop.aborted().await;
  }

  let _ = accept_task.await;
  let _ = fs::remove_file(&cfg.sock_path);
  let _ = fs::remove_file(daemon_lock_path(&cfg.sock_path));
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
      } => {
        let resp = create_daemon_session(
          &state,
          uuid,
          mode,
          idle_timeout_sec,
          peer_visible_ip,
          &client_prof_byte_li,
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

fn encode_codec<T: Encode>(val: &T) -> Vec<u8> {
  let mut buf = vec![0u8; 4096];
  let mut w = Writer::new(&mut buf);
  if val.encode(&mut w).is_ok() {
    let n = w.position();
    buf.truncate(n);
    buf
  } else {
    Vec::new()
  }
}

fn decode_codec<T: for<'de> Decode<'de>>(raw: &[u8]) -> Result<T> {
  let mut r = Reader::new(raw);
  Ok(T::decode(&mut r)?)
}

async fn handle_ipc_tcp_punch(
  state: &Rc<DaemonState>,
  uuid: [u8; 16],
  peer_visible_ip: Option<IpAddr>,
  client_cand_raw: &[u8],
) -> IpcResp {
  let cli_cand: TcpPunchCand = match decode_codec(client_cand_raw) {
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
  let server_cand_byte_li = encode_codec(&prep.cand);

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

fn create_daemon_session(
  state: &Rc<DaemonState>,
  uuid: [u8; 16],
  mode: SessionMode,
  idle_timeout_sec: u64,
  peer_visible_ip: Option<IpAddr>,
  client_prof_raw: &[u8],
) -> IpcResp {
  let key = ObfsKey::from_uuid(uuid);
  let sid = key.session_id();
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
      };
    }
  };

  let server_prof = {
    let bp = state.boot_pool.borrow();
    bp.build_profile(SERVER_GLARE_NONCE, peer_visible_ip.or(state.loopback_ip))
  };
  let server_prof_byte_li = encode_codec(&server_prof);

  if !client_prof_raw.is_empty()
    && let Ok(cli_prof) = decode_codec::<DualStackProfile>(client_prof_raw)
  {
    mux_daemon_spray(&state.mux, sid, &server_prof, &cli_prof);
    let spray_state = Rc::clone(state);
    let srv_p = server_prof.clone();
    let cli_p = cli_prof.clone();
    spawn_local(async move {
      // Repeat outbound punch bursts briefly so NAT pinholes stay open across ProxyJump SSH ack latency.
      for delay_ms in [60u64, 140, 260, 420, 680] {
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
    let srv_sym = server_prof;
    let cli_sym = cli_prof;
    spawn_local(async move {
      run_mux_sym_server_punch(&mux_sym, key, &srv_sym, &cli_sym, Duration::from_secs(3)).await;
    })
    .detach();
  }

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
              sid,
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
          };
        }
      }
    }
    SessionMode::Exec { cmd_li } => match ExecSession::spawn(&cmd_li) {
      Ok(exec) => {
        spawn_local(async move {
          run_exec_session(Rc::clone(&st), sid, handle, exec, idle_timeout_sec).await;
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
  }
}

async fn run_pty_session(
  state: Rc<DaemonState>,
  _sid: u64,
  handle: MuxSessionHandle,
  mut pty: PtySession,
  col_cnt: u16,
  row_cnt: u16,
  idle_timeout_sec: u64,
) {
  let mut host = SspHost::new(col_cnt.max(1), row_cnt.max(1));
  let started_at = Instant::now();
  let mut last_contact = started_at;
  let mut exit_at: Option<Instant> = None;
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
    let wait_dur = if host.next_flush_at().is_some() && !disconnected {
      COALESCE_TICK
    } else {
      WATCH_TICK
    };

    if pty_done {
      if let Ok(dgram) = timeout(wait_dur, handle.recv_datagram()).await {
        match dgram {
          Some(raw) => {
            last_contact = Instant::now();
            let mut r = Reader::new(&raw);
            if let Ok(msg) = UserMsg::decode(&mut r) {
              for act in host.on_user_msg(&msg) {
                match act {
                  UserAction::Input(bytes) => {
                    let _ = pty.write(&bytes);
                  }
                  UserAction::Resize { col_cnt, row_cnt } => {
                    let _ = pty.resize(col_cnt, row_cnt);
                  }
                }
              }
            }
          }
          None => break,
        }
      }
    } else {
      let dgram_fut = handle.recv_datagram();
      let pty_fut = pty.recv();
      let combined = select(dgram_fut, pty_fut);
      if let Ok(evt) = timeout(wait_dur, combined).await {
        match evt {
          Either::Left(Some(raw)) => {
            last_contact = Instant::now();
            let mut r = Reader::new(&raw);
            if let Ok(msg) = UserMsg::decode(&mut r) {
              for act in host.on_user_msg(&msg) {
                match act {
                  UserAction::Input(bytes) => {
                    let _ = pty.write(&bytes);
                  }
                  UserAction::Resize { col_cnt, row_cnt } => {
                    let _ = pty.resize(col_cnt, row_cnt);
                  }
                }
              }
            }
          }
          Either::Left(None) => break,
          Either::Right(Some(PtyEvent::Output(bytes))) => {
            let reply = host.push_pty_bytes(&bytes, Instant::now());
            if !reply.is_empty() {
              let _ = pty.write(&reply);
            }
            while let Some(more) = pty.try_recv() {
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
                  pty_done = true;
                  break;
                }
              }
            }
          }
          Either::Right(Some(PtyEvent::Exit(code))) => {
            host.mark_exit(code, Instant::now());
            exit_at = Some(Instant::now());
            pty_done = true;
          }
          Either::Right(None) => {
            pty_done = true;
            if exit_at.is_none() {
              host.mark_exit(0, Instant::now());
              exit_at = Some(Instant::now());
            }
          }
        }
      }
    }

    let now = Instant::now();
    last_contact = last_contact.max(handle.last_recv_at());
    if now.saturating_duration_since(last_contact) <= SILENCE_DISCONNECT {
      let force = exit_at.is_some();
      let st = handle.stats();
      let bw = if st.delivery_rate_bps > 0 {
        st.delivery_rate_bps
      } else {
        st.pacing_rate_bps / 2
      };
      let rtt_us = u64::try_from(st.srtt.as_micros()).unwrap_or(u64::MAX);
      for frag in host.poll_frame_li_with_net(now, DEFAULT_DGRAM_MAX, force, bw, rtt_us) {
        let _ = handle.try_send_datagram(frag);
      }
    }
  }
  let _ = handle.close().await;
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

async fn run_exec_session(
  state: Rc<DaemonState>,
  _sid: u64,
  handle: MuxSessionHandle,
  mut exec: ExecSession,
  idle_timeout_sec: u64,
) {
  let started_at = Instant::now();
  let mut last_contact = started_at;
  let mut out_stream: Option<u32> = None;
  let mut buffered_li: Vec<(Bytes, bool)> = Vec::new();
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
      for (payload, fin) in buffered_li.drain(..) {
        let _ = handle.send(sid, payload, fin).await;
      }
      if exit_code_opt.is_some() {
        drain_exec_peer_close(&handle, Duration::from_millis(3000)).await;
        break;
      }
    }

    let now = Instant::now();
    last_contact = last_contact.max(handle.last_recv_at());
    if idle_timeout_sec > 0
      && now.saturating_duration_since(last_contact) >= Duration::from_secs(idle_timeout_sec)
    {
      exec.terminate();
      break;
    }

    let stream_fut = handle.recv();
    let dgram_fut = handle.recv_datagram();
    let net_fut = select(stream_fut, dgram_fut);

    let net_evt = if exec_done {
      if out_stream.is_none() {
        if now.saturating_duration_since(started_at) >= HANDSHAKE_WAIT_MAX {
          break;
        }
        let _ = timeout(WATCH_TICK, handle.wait_established(WATCH_TICK)).await;
        continue;
      }
      if exit_code_opt.is_some() {
        drain_exec_peer_close(&handle, Duration::from_millis(3000)).await;
        break;
      }
      timeout(WATCH_TICK, net_fut).await.ok()
    } else {
      match timeout(WATCH_TICK, select(exec.recv(), net_fut)).await {
        Ok(Either::Left(Some(ExecEvent::Stdout(b)))) => {
          let payload = ExecStreamFrame::Stdout(b).encode_bytes();
          if let Some(sid) = out_stream {
            let _ = handle.send(sid, payload, false).await;
          } else {
            buffered_li.push((payload, false));
          }
          None
        }
        Ok(Either::Left(Some(ExecEvent::Stderr(b)))) => {
          let payload = ExecStreamFrame::Stderr(b).encode_bytes();
          if let Some(sid) = out_stream {
            let _ = handle.send(sid, payload, false).await;
          } else {
            buffered_li.push((payload, false));
          }
          None
        }
        Ok(Either::Left(Some(ExecEvent::Exit(code)))) => {
          exit_code_opt = Some(code);
          exec_done = true;
          let payload = ExecStreamFrame::Exit(code).encode_bytes();
          if let Some(sid) = out_stream {
            let _ = handle.send(sid, payload, true).await;
            drain_exec_peer_close(&handle, Duration::from_millis(3000)).await;
            break;
          }
          buffered_li.push((payload, true));
          None
        }
        Ok(Either::Left(None)) => {
          exec_done = true;
          if exit_code_opt.is_none() {
            exit_code_opt = Some(1);
            let payload = ExecStreamFrame::Exit(1).encode_bytes();
            if let Some(sid) = out_stream {
              let _ = handle.send(sid, payload, true).await;
              drain_exec_peer_close(&handle, Duration::from_millis(3000)).await;
              break;
            }
            buffered_li.push((payload, true));
          }
          None
        }
        Ok(Either::Right(ev)) => Some(ev),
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
      }
      Some(Either::Right(None)) => break,
      None => {}
    }
  }
  let _ = handle.close().await;
}
