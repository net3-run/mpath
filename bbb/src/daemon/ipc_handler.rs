//! Daemon UDS IPC dispatch: peer UID verification, session lifecycle and punch orchestration.

#[cfg(target_os = "linux")]
use std::mem::{size_of, zeroed};
#[cfg(unix)]
use std::os::fd::AsRawFd;
use std::{
  cell::RefCell,
  net::{IpAddr, Ipv4Addr},
  process,
  rc::Rc,
  time::Duration,
};

#[cfg(unix)]
use hio::net::AsDriverSock;
use hio::{
  Either, select, spawn_local,
  sync::{AbortSource, Notify},
  time::sleep,
  uds::UnixStream,
};
use mpath_boot::{
  SERVER_GLARE_NONCE, TcpPunchCand, mux_daemon_spray, obfs_tcp_sim_open, prepare_tcp_punch,
  run_mux_sym_server_punch,
};
use mpath_codec::{Error as CodecError, decode_exact, encode_to_vec};
use mpath_core::MpConfig;
use mpath_obfs::ObfsKey;
use mpath_punch::DualStackProfile;

use super::{
  DaemonState, PUNCH_BURST_MS, SYM_PUNCH_WINDOW, SessionEntry, TCP_SIM_OPEN_TIMEOUT, exec_session,
  pty_session::{PtyRunCtx, run_pty_session},
};
use crate::{
  exec::ExecSession,
  ipc::{IpcReq, IpcResp, MAX_SESSION_CNT, MODE_TAG_PTY, SessionMode, recv_ipc, send_ipc},
  pty::PtySpec,
  status,
};

/// Verifies the UDS peer's effective UID matches this daemon before reading any request.
#[cfg(target_os = "linux")]
fn peer_uid_matches(stream: &UnixStream) -> bool {
  let fd = stream.driver_sock().as_raw_fd();
  // SAFETY: `ucred` is POD initialized to zero before `SO_PEERCRED` fills it for `fd`.
  let mut cred: libc::ucred = unsafe { zeroed() };
  let mut len = size_of::<libc::ucred>() as libc::socklen_t;
  // SAFETY: `fd` is an open Unix stream socket and `cred`/`len` are valid writable buffers.
  let rc = unsafe {
    libc::getsockopt(
      fd,
      libc::SOL_SOCKET,
      libc::SO_PEERCRED,
      (&raw mut cred).cast(),
      &raw mut len,
    )
  };
  // SAFETY: `geteuid` takes no arguments and cannot fail.
  rc == 0 && len as usize == size_of::<libc::ucred>() && cred.uid == unsafe { libc::geteuid() }
}

#[cfg(all(unix, not(target_os = "linux")))]
fn peer_uid_matches(stream: &UnixStream) -> bool {
  let fd = stream.driver_sock().as_raw_fd();
  let mut peer_uid: libc::uid_t = 0;
  let mut peer_gid: libc::gid_t = 0;
  // SAFETY: `fd` is an open Unix stream socket and both output pointers are valid.
  let rc = unsafe { libc::getpeereid(fd, &raw mut peer_uid, &raw mut peer_gid) };
  // SAFETY: `geteuid` takes no arguments and cannot fail.
  rc == 0 && peer_uid == unsafe { libc::geteuid() }
}

#[cfg(not(unix))]
fn peer_uid_matches(_stream: &UnixStream) -> bool {
  true
}

pub(super) async fn handle_ipc_conn(state: Rc<DaemonState>, mut stream: UnixStream) {
  if !peer_uid_matches(&stream) {
    log::warn!("bbb daemon rejected UDS connection from foreign UID");
    return;
  }
  let pid = process::id();
  loop {
    let Ok(req) = recv_ipc::<IpcReq>(&mut stream).await else {
      return;
    };
    let resp = match req {
      IpcReq::Ping => IpcResp::Pong { pid },
      IpcReq::CreateSession {
        uuid,
        mode,
        idle_timeout_sec,
        peer_visible_ip,
        client_prof_byte_li,
        rebootstrap,
      } => create_daemon_session(
        &state,
        uuid,
        mode,
        idle_timeout_sec,
        peer_visible_ip,
        &client_prof_byte_li,
        rebootstrap,
      ),
      IpcReq::TcpPunch {
        uuid,
        peer_visible_ip,
        client_cand_byte_li,
      } => handle_ipc_tcp_punch(&state, uuid, peer_visible_ip, &client_cand_byte_li).await,
      IpcReq::ListSession => IpcResp::SessionList {
        session_li: state.session_list(),
      },
      IpcReq::AttachSession {
        uuid,
        peer_visible_ip,
        client_prof_byte_li,
      } => attach_daemon_session(&state, uuid, peer_visible_ip, &client_prof_byte_li),
      IpcReq::KillSession { uuid } => {
        let ok = state.session_kill(uuid);
        IpcResp::SessionKilled {
          ok,
          err_msg: if ok {
            String::new()
          } else {
            "session not found".to_owned()
          },
        }
      }
    };
    if send_ipc(&mut stream, &resp).await.is_err() {
      return;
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
  let server_cand_byte_li = match encode_to_vec(&prep.cand, 256) {
    Ok(byte_li) => byte_li,
    Err(err) => {
      return IpcResp::TcpPunchReady {
        ok: false,
        err_msg: err.to_string(),
        server_cand_byte_li: Vec::new(),
      };
    }
  };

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

/// Fires outbound punch bursts and synchronized-open server lanes for one peer profile.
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

/// Builds the server profile plus its wire bytes; an encode failure is reported to the peer.
fn server_profile(
  state: &Rc<DaemonState>,
  peer_visible_ip: Option<IpAddr>,
) -> Result<(DualStackProfile, Vec<u8>), CodecError> {
  let server_prof = {
    let bp = state.boot_pool.borrow();
    bp.build_profile(SERVER_GLARE_NONCE, peer_visible_ip.or(state.loopback_ip))
  };
  let byte_li = encode_to_vec(&server_prof, 256)?;
  Ok((server_prof, byte_li))
}

/// `SessionCreated` failure with no transport details.
fn create_fail(err_msg: impl Into<String>) -> IpcResp {
  IpcResp::SessionCreated {
    ok: false,
    err_msg: err_msg.into(),
    server_prof_byte_li: Vec::new(),
    tcp_v4_port: 0,
    tcp_v6_port: 0,
    recreated: false,
  }
}

fn attach_daemon_session(
  state: &Rc<DaemonState>,
  uuid: [u8; 16],
  peer_visible_ip: Option<IpAddr>,
  client_prof_raw: &[u8],
) -> IpcResp {
  let fail = |err: String| IpcResp::SessionAttached {
    ok: false,
    err_msg: err,
    transport_uuid: [0u8; 16],
    server_prof_byte_li: Vec::new(),
    tcp_v4_port: 0,
    tcp_v6_port: 0,
    mode: SessionMode::Exec { cmd_li: Vec::new() },
  };
  let Some(mode) = state.session_mode(uuid) else {
    return fail("session not found".to_owned());
  };
  if mode.tag() != MODE_TAG_PTY {
    return fail("only PTY sessions can be attached".to_owned());
  }
  let mut transport_uuid = [0u8; 16];
  if let Err(err) = getrandom::fill(&mut transport_uuid) {
    return fail(format!("getrandom failed: {err}"));
  }
  let (server_prof, server_prof_byte_li) = match server_profile(state, peer_visible_ip) {
    Ok(pair) => pair,
    Err(err) => return fail(err.to_string()),
  };
  let attach_key = ObfsKey::from_uuid(transport_uuid);
  let new_sid = attach_key.session_id();
  let mp_cfg = MpConfig {
    idle_timeout: Duration::ZERO,
    ..Default::default()
  };
  let new_handle = match state.mux.register(attach_key, mp_cfg) {
    Ok(h) => h,
    Err(err) => return fail(err.to_string()),
  };
  respray_punch(state, attach_key, new_sid, &server_prof, client_prof_raw);
  if !state.install_attach(uuid, new_handle, new_sid) {
    state.mux.unregister(new_sid);
    return fail("session exited during attach".to_owned());
  }
  IpcResp::SessionAttached {
    ok: true,
    err_msg: String::new(),
    transport_uuid,
    server_prof_byte_li,
    tcp_v4_port: state.tcp_v4_port,
    tcp_v6_port: state.tcp_v6_port,
    mode,
  }
}

#[expect(
  clippy::too_many_arguments,
  reason = "daemon session creation needs the state, identity, mode, and limits"
)]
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
  let (server_prof, server_prof_byte_li) = match server_profile(state, peer_visible_ip) {
    Ok(pair) => pair,
    Err(err) => return create_fail(err.to_string()),
  };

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
  if state.session_cnt() >= MAX_SESSION_CNT {
    return create_fail(format!("too many live sessions (max {MAX_SESSION_CNT})"));
  }
  let handle = match state.mux.register(key, mp_cfg) {
    Ok(h) => h,
    Err(err) => return create_fail(err.to_string()),
  };

  respray_punch(state, key, sid, &server_prof, client_prof_raw);
  state.inc_session();
  let abort = AbortSource::new();
  let session_stop = abort.token();
  let attach_slot = Rc::new(RefCell::new(None));
  let attach_notify = Rc::new(Notify::new());
  let entry = SessionEntry {
    uuid,
    mode: mode.clone(),
    created_unix: status::unix_now(),
    attach_slot: Rc::clone(&attach_slot),
    attach_notify: Rc::clone(&attach_notify),
    abort,
  };

  let spawn_res = match mode {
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
          state.session_add(entry);
          let st = Rc::clone(state);
          spawn_local(async move {
            run_pty_session(
              Rc::clone(&st),
              handle,
              pty,
              PtyRunCtx {
                size: (col_cnt, row_cnt),
                idle_timeout_sec,
                stop: session_stop,
                initial_sid: sid,
                attach_slot,
                attach_notify,
              },
            )
            .await;
            st.session_remove(uuid);
            st.dec_session();
          })
          .detach();
          Ok(())
        }
        Err(err) => Err(err),
      }
    }
    SessionMode::Exec { cmd_li } => match ExecSession::spawn(&cmd_li) {
      Ok(exec) => {
        state.session_add(entry);
        let st = Rc::clone(state);
        spawn_local(async move {
          exec_session::run_exec_session(
            Rc::clone(&st),
            handle,
            exec,
            idle_timeout_sec,
            session_stop,
          )
          .await;
          st.mux.unregister(sid);
          st.session_remove(uuid);
          st.dec_session();
        })
        .detach();
        Ok(())
      }
      Err(err) => Err(err),
    },
  };

  match spawn_res {
    Ok(()) => IpcResp::SessionCreated {
      ok: true,
      err_msg: String::new(),
      server_prof_byte_li,
      tcp_v4_port: state.tcp_v4_port,
      tcp_v6_port: state.tcp_v6_port,
      // A re-bootstrap that had to register a new session invalidates the peer's old paths.
      recreated: rebootstrap,
    },
    Err(err) => {
      state.mux.unregister(sid);
      state.dec_session();
      create_fail(err.to_string())
    }
  }
}
