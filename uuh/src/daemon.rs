use std::{
  cell::{Cell, RefCell},
  fs,
  net::{IpAddr, Ipv4Addr, SocketAddr},
  path::PathBuf,
  process,
  rc::Rc,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_boot::{
  SERVER_GLARE_NONCE, SharedBootPool, bind_multi_lane_udp_pool, daemon_spray_obfs_punch,
  local_port_li,
};
use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_core::{MpConfig, StreamClass};
use mpath_obfs::ObfsKey;
use mpath_punch::{DualStackProfile, Either, select2};
use mpath_qio::{MuxSessionHandle, QioMpMux, QioUdpLink, TcpListener};
use qio::{
  chan::OneshotTx,
  net::current_net_core,
  spawn_local,
  sync::{AbortSource, Notify},
  time::{sleep, timeout},
  uds::{UnixListener, UnixStream},
};
use uuh_term::{SspHost, UserAction, UserMsg};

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

/// Startup configuration for the per-user multi-session `uuh --daemon`.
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
  mux: QioMpMux,
  boot_pool: RefCell<SharedBootPool>,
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

/// Runs the shared per-user `uuh --daemon` inside the caller's `qio::Runtime`.
pub async fn run_daemon(
  cfg: DaemonCfg,
  ready_tx: Option<OneshotTx<DaemonReadyInfo>>,
) -> Result<()> {
  prepare_sock_dir(&cfg.sock_path)?;
  let _ = fs::remove_file(&cfg.sock_path);

  let pool = bind_multi_lane_udp_pool(
    false,
    usize::from(cfg.port_cnt).clamp(1, 8),
    cfg.loopback_ip,
  )?;
  let pub_v4_port_li = local_port_li(&pool.pub_v4_li);
  let pub_v6_port_li = local_port_li(&pool.pub_v6_li);
  let priv_v4_port_li = local_port_li(&pool.priv_v4_li);
  let priv_v6_port_li = local_port_li(&pool.priv_v6_li);

  let mut all_udp_li: Vec<QioUdpLink> = Vec::new();
  all_udp_li.extend(pool.pub_v4_li);
  all_udp_li.extend(pool.pub_v6_li);
  all_udp_li.extend(pool.priv_v4_li);
  all_udp_li.extend(pool.priv_v6_li);

  let tcp_bind_sa = match cfg.loopback_ip {
    Some(ip) => SocketAddr::new(ip, 0),
    None => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
  };
  let tcp_listener = TcpListener::bind(tcp_bind_sa).await?;
  let tcp_port = tcp_listener
    .local_addr()
    .to_socket_addr()
    .map_err(|_| Error::Ipc("tcp listener missing socket addr".into()))?
    .port();

  let mux = QioMpMux::new(all_udp_li, vec![tcp_listener])?;
  let udp_port_li = mux.udp_port_li();

  // Initialize boot pool immediately from local interface info (<1ms), then refresh STUN asynchronously.
  let boot_pool = SharedBootPool::from_parts(
    pub_v4_port_li,
    pub_v6_port_li,
    priv_v4_port_li,
    priv_v6_port_li,
    tcp_port,
    Default::default(),
    Default::default(),
  );

  let uds_listener = UnixListener::bind(current_net_core(), &cfg.sock_path)?;
  let pty_reactor = PtyReactor::new()?;
  let state = Rc::new(DaemonState {
    mux,
    boot_pool: RefCell::new(boot_pool),
    pty_reactor,
    active_cnt: Cell::new(0),
    zero_since: Cell::new(Some(Instant::now())),
    stop: AbortSource::new(),
    state_notify: Notify::new(),
  });

  if cfg.loopback_ip.is_none() {
    let st = Rc::clone(&state);
    spawn_local(async move {
      let mut tmp_pool = {
        let b = st.boot_pool.borrow();
        let prof = b.build_profile(SERVER_GLARE_NONCE, None);
        let _ = prof;
        SharedBootPool::new(Vec::new(), Vec::new(), Vec::new(), Vec::new(), b.tcp_port()).await
      };
      let _ = tmp_pool.refresh_if_stale(Duration::ZERO).await;
    })
    .detach();
    state
      .boot_pool
      .borrow_mut()
      .refresh_if_stale(STUN_REFRESH_AGE)
      .await;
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
      let stream = match select2(accept_state.stop.aborted(), uds_listener.accept()).await {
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
        client_prof_byte_li,
      } => {
        let resp =
          create_daemon_session(&state, uuid, mode, idle_timeout_sec, &client_prof_byte_li);
        if send_ipc(&mut stream, &resp).await.is_err() {
          return;
        }
      }
    }
  }
}

fn encode_prof(prof: &DualStackProfile) -> Vec<u8> {
  let mut buf = vec![0u8; 4096];
  let mut w = Writer::new(&mut buf);
  if prof.encode(&mut w).is_ok() {
    let n = w.position();
    buf.truncate(n);
    buf
  } else {
    Vec::new()
  }
}

fn decode_prof(raw: &[u8]) -> Result<DualStackProfile> {
  let mut r = Reader::new(raw);
  Ok(DualStackProfile::decode(&mut r)?)
}

fn create_daemon_session(
  state: &Rc<DaemonState>,
  uuid: [u8; 16],
  mode: SessionMode,
  idle_timeout_sec: u64,
  client_prof_raw: &[u8],
) -> IpcResp {
  let key = ObfsKey::from_uuid(uuid);
  let sid = key.session_id();
  let mp_cfg = MpConfig {
    // Heartbeat/timeout policy is governed explicitly at the `uuh` session layer.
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
        tcp_port: 0,
      };
    }
  };

  if !client_prof_raw.is_empty()
    && let Ok(cli_prof) = decode_prof(client_prof_raw)
  {
    daemon_spray_obfs_punch(&state.mux, sid, &cli_prof);
  }

  let (server_prof, tcp_port) = {
    let bp = state.boot_pool.borrow();
    (bp.build_profile(SERVER_GLARE_NONCE, None), bp.tcp_port())
  };
  let server_prof_byte_li = encode_prof(&server_prof);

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
            tcp_port: 0,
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
          tcp_port: 0,
        };
      }
    },
  }

  IpcResp::SessionCreated {
    ok: true,
    err_msg: String::new(),
    server_prof_byte_li,
    tcp_port,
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
  let mut last_contact = Instant::now();
  let mut exit_at: Option<Instant> = None;
  let mut last_pty_reply = Vec::new();
  let _ = &mut last_pty_reply;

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
        "uuh pty session timed out after {}s without contact",
        silence.as_secs()
      );
      pty.terminate();
      break;
    }
    if let Some(ex) = exit_at
      && now.saturating_duration_since(ex) >= Duration::from_millis(600)
    {
      break;
    }

    let disconnected = silence > SILENCE_DISCONNECT;
    let wait_dur = if host.next_flush_at(now).is_some() && !disconnected {
      COALESCE_TICK
    } else {
      WATCH_TICK
    };

    let dgram_fut = handle.recv_datagram();
    let pty_fut = pty.recv();
    let combined = select2(dgram_fut, pty_fut);
    if let Ok(evt) = timeout(wait_dur, combined).await {
      match evt {
        Either::Left(Some(raw)) => {
          last_contact = Instant::now();
          let mut r = Reader::new(&raw);
          if let Ok(msg) = UserMsg::decode(&mut r) {
            for act in host.on_user_msg(&msg) {
              match act {
                UserAction::Key(bytes) => {
                  let _ = pty.write(&bytes);
                }
                UserAction::Resize { col_cnt, row_cnt } => {
                  let _ = pty.resize(col_cnt, row_cnt);
                  host.resize(col_cnt, row_cnt, Instant::now());
                }
              }
            }
          }
        }
        Either::Left(None) => break,
        Either::Right(Some(PtyEvent::Output(bytes))) => {
          host.push_pty_bytes(&bytes, Instant::now());
          while let Some(more) = pty.try_recv() {
            match more {
              PtyEvent::Output(b) => host.push_pty_bytes(&b, Instant::now()),
              PtyEvent::Exit(code) => {
                host.mark_exit(code, Instant::now());
                exit_at = Some(Instant::now());
                break;
              }
            }
          }
        }
        Either::Right(Some(PtyEvent::Exit(code))) => {
          host.mark_exit(code, Instant::now());
          exit_at = Some(Instant::now());
        }
        Either::Right(None) => {
          if exit_at.is_none() {
            host.mark_exit(0, Instant::now());
            exit_at = Some(Instant::now());
          }
        }
      }
    }

    let now = Instant::now();
    last_contact = last_contact.max(handle.last_recv_at());
    if now.saturating_duration_since(last_contact) <= SILENCE_DISCONNECT {
      let force = exit_at.is_some();
      for frag in host.poll_frame_li(now, DEFAULT_DGRAM_MAX, force) {
        let _ = handle.try_send_datagram(frag);
      }
    }
  }
  let _ = handle.close().await;
}

async fn run_exec_session(
  state: Rc<DaemonState>,
  _sid: u64,
  handle: MuxSessionHandle,
  mut exec: ExecSession,
  idle_timeout_sec: u64,
) {
  let mut last_contact = Instant::now();
  let mut out_stream: Option<u32> = None;
  let mut buffered_li: Vec<(Bytes, bool)> = Vec::new();
  let mut rx_decoder = ExecFrameDecoder::default();
  let mut exit_code_opt: Option<i32> = None;

  // Wait briefly or concurrently while running command for peer session establishment.
  loop {
    if state.stop.is_aborted() {
      exec.terminate();
      break;
    }

    if out_stream.is_none()
      && let Ok(_) = handle.wait_established(Duration::from_millis(5)).await
      && let Ok(sid) = handle.open_stream(StreamClass::Highspeed, true).await
    {
      out_stream = Some(sid);
      for (payload, fin) in buffered_li.drain(..) {
        let _ = handle.send(sid, payload, fin).await;
      }
      if exit_code_opt.is_some() {
        sleep(Duration::from_millis(80)).await;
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

    let exec_fut = exec.recv();
    let stream_fut = handle.recv();
    let dgram_fut = handle.recv_datagram();
    let net_fut = select2(stream_fut, dgram_fut);

    match timeout(WATCH_TICK, select2(exec_fut, net_fut)).await {
      Ok(Either::Left(Some(ExecEvent::Stdout(b)))) => {
        let payload = ExecStreamFrame::Stdout(b).encode_bytes();
        if let Some(sid) = out_stream {
          let _ = handle.send(sid, payload, false).await;
        } else {
          buffered_li.push((payload, false));
        }
      }
      Ok(Either::Left(Some(ExecEvent::Stderr(b)))) => {
        let payload = ExecStreamFrame::Stderr(b).encode_bytes();
        if let Some(sid) = out_stream {
          let _ = handle.send(sid, payload, false).await;
        } else {
          buffered_li.push((payload, false));
        }
      }
      Ok(Either::Left(Some(ExecEvent::Exit(code)))) => {
        exit_code_opt = Some(code);
        let payload = ExecStreamFrame::Exit(code).encode_bytes();
        if let Some(sid) = out_stream {
          let _ = handle.send(sid, payload, true).await;
          sleep(Duration::from_millis(80)).await;
          break;
        }
        buffered_li.push((payload, true));
      }
      Ok(Either::Left(None)) => break,
      Ok(Either::Right(Either::Left(Some(chunk)))) => {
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
      Ok(Either::Right(Either::Left(None))) => break,
      Ok(Either::Right(Either::Right(Some(_hb)))) => {
        last_contact = Instant::now();
      }
      Ok(Either::Right(Either::Right(None))) => break,
      Err(_) => {}
    }
  }
  let _ = handle.close().await;
}
