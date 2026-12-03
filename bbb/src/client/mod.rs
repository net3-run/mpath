//! SSH-bootstrapped and direct `bbb` clients: options, bootstrap and session entry.

mod boot;
mod exec_session;
mod pty_session;
mod roam;

#[cfg(unix)]
use std::mem::zeroed;
#[cfg(not(unix))]
use std::thread;
use std::{
  io::{self, Read},
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  path::PathBuf,
  rc::Rc,
  time::Duration,
};

use bbb_term::PredictMode;
pub use boot::boot_ssh_bbb_conn;
use bytes::Bytes;
use exec_session::run_exec_client;
#[cfg(unix)]
use hio::chan::MAsyncTx;
use hio::{
  JoinHandle, Runtime,
  chan::{AsyncRx, mpsc},
};
#[cfg(unix)]
use hio::{
  spawn_blocking, spawn_local,
  watch::{RawPollKind, wait_raw_fd},
};
#[cfg(unix)]
use libc::{EAGAIN, EINTR, EWOULDBLOCK, S_IFMT, S_IFREG, STDIN_FILENO, c_void, fstat, read, stat};
use mpath_core::{MpConfig, Role};
use mpath_ctl::ControlChannel;
use mpath_hio::{HioLink, HioMpConn, HioMpPathAdder, HioUdpLink, SlabPage, dial_mux_tcp};
use mpath_link::LinkAddr;
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_punch::PunchedPath;
use mpath_ssh::{HostKeyPolicy, RequestTty, SshAuthConfig, SshTarget};
use pty_session::run_pty_client;
pub use roam::{reconnect_backoff_sec, reconnect_banner_text};

use crate::{
  Error, Result,
  cli::resolve_session_mode,
  ipc::{SessionMode, default_sock_path},
  reconnect::{ReconnectCtx, spawn_tcp_lane},
  status::{ClientKind, ClientPhase, PubCtx},
  tty::{local_tty_info, stdin_is_tty, stdout_is_tty},
};

const STDIN_READ_BUF: usize = 8192;
/// Diagnostic hooks for exercising roaming on a healthy network, unset in normal use.
pub(super) const ROAM_TEST_ENV_SEC: &str = "BBB_ROAM_TEST_SEC";
pub(super) const ROAM_TEST_ENV_SSH_ONLY: &str = "BBB_ROAM_TEST_SSH_ONLY";

type ObfsPunchedPath = PunchedPath<ObfsLink<HioLink, SlabPage>>;
type StdinReader = (AsyncRx<mpsc::Ring<Option<Bytes>>>, Option<JoinHandle<()>>);
pub(crate) type ClientConn = HioMpConn<ObfsLink<HioLink, SlabPage>>;
pub(super) type PathAdder = HioMpPathAdder<ObfsLink<HioLink, SlabPage>>;

/// Parameters for running an SSH-bootstrapped `bbb` client session.
#[derive(Clone, Debug)]
pub struct SshClientOpt {
  pub user: Option<String>,
  pub host: String,
  pub ssh_port: Option<u16>,
  pub identity_opt: Option<PathBuf>,
  pub host_key_policy: HostKeyPolicy,
  pub auth_cfg: SshAuthConfig,
  pub remote_bin: String,
  pub sock: Option<PathBuf>,
  pub daemon_idle_sec: u64,
  pub port_cnt: u16,
  pub tcp_only: bool,
  pub timeout_sec: u64,
  pub predict: PredictMode,
  pub force_tty: bool,
  pub disable_tty: bool,
  pub cmd_li: Vec<String>,
}

/// Parameters for connecting directly to a pre-registered daemon session without SSH.
#[derive(Clone, Debug)]
pub struct DirectClientOpt {
  pub addr: SocketAddr,
  pub uuid: [u8; 16],
  pub tcp_only: bool,
  pub predict: PredictMode,
  pub force_tty: bool,
  pub disable_tty: bool,
  pub cmd_li: Vec<String>,
}

/// Transport, diagnostics and roaming handles shared by every session loop.
pub(super) struct SessionIo {
  pub key: ObfsKey,
  pub srv_udp_li: Vec<LinkAddr>,
  pub tcp_sa_li: Vec<SocketAddr>,
  pub stat_ctx: PubCtx,
  pub reconnect: Option<Rc<ReconnectCtx>>,
}

/// Classifies the negotiated session mode for status reporting.
const fn client_kind(mode: &SessionMode) -> ClientKind {
  match mode {
    SessionMode::Pty { .. } => ClientKind::Pty,
    SessionMode::Exec { .. } => ClientKind::Exec,
  }
}

/// Runs the SSH-bootstrapped `bbb` client, returning the remote exit code.
pub fn run_ssh_client(opt: SshClientOpt) -> Result<i32> {
  let target = SshTarget::resolve(
    &opt.host,
    opt.user.as_deref(),
    opt.ssh_port,
    opt.identity_opt.as_deref(),
    Some(opt.host_key_policy),
  );
  run_ssh_client_with_target(&target, &opt)
}

/// Resolves the negotiated session mode with live local terminal dimensions inside `hio::Runtime`.
fn resolve_runtime_mode(
  force_tty: bool,
  disable_tty: bool,
  request_tty: RequestTty,
  cmd_li: Vec<String>,
) -> SessionMode {
  let info = local_tty_info();
  resolve_session_mode(
    force_tty,
    disable_tty,
    request_tty,
    stdin_is_tty(),
    stdout_is_tty(),
    (
      if info.col > 0 { info.col } else { 80 },
      if info.row > 0 { info.row } else { 24 },
    ),
    cmd_li,
  )
}

/// Connects a single pre-authenticated [`ObfsPunchedPath`] and waits for mpath establishment.
pub(crate) async fn connect_single_path(
  path: ObfsPunchedPath,
  wait_dur: Duration,
) -> Result<ClientConn> {
  let conn = HioMpConn::from_punched(
    Role::Client,
    vec![path],
    MpConfig {
      idle_timeout: Duration::ZERO,
      ..Default::default()
    },
  )?;
  conn.wait_established(wait_dur).await?;
  Ok(conn)
}

/// Dials a daemon mux TCP endpoint and waits for mpath establishment.
pub(crate) async fn connect_tcp_path(
  sa: SocketAddr,
  key: ObfsKey,
  wait_dur: Duration,
) -> Result<ClientConn> {
  let tcp = dial_mux_tcp(sa, key, wait_dur).await?;
  let path = PunchedPath {
    link: ObfsLink::new(HioLink::Tcp(tcp.into_inner()), key, true),
    remote: LinkAddr::from_tcp_addr(sa),
    rtt: Duration::from_millis(2),
  };
  connect_single_path(path, wait_dur).await
}

/// Runs `bbb` against an explicit [`SshTarget`] (shared by CLI and integration tests).
pub fn run_ssh_client_with_target(target: &SshTarget, opt: &SshClientOpt) -> Result<i32> {
  let mut uuid = [0u8; 16];
  getrandom::fill(&mut uuid)?;
  let key = ObfsKey::from_uuid(uuid);

  Runtime::new()?.block_on(async move {
    let mode = resolve_runtime_mode(
      opt.force_tty,
      opt.disable_tty,
      target.request_tty,
      opt.cmd_li.clone(),
    );

    let (boot, srv_udp_li, tcp_sa_li, ctl, _peer_ip) =
      boot_ssh_bbb_conn(target, opt, key, mode.clone()).await?;
    let (conn, _boot_race, _) = boot.into_parts();
    // Keep the reliable carriers warm from the start, not only after punched UDP dies.
    if !opt.tcp_only {
      spawn_tcp_lane(conn.path_adder(), &tcp_sa_li, key);
    }
    let stat_ctx = PubCtx {
      sock_path: default_sock_path(opt.sock.as_deref()),
      uuid,
      peer: opt.host.clone(),
      kind: client_kind(&mode),
      tcp_only: opt.tcp_only,
    };
    // Roaming recovery keeps the ability to re-run the bootstrap handshake over SSH.
    let reconnect = Some(Rc::new(ReconnectCtx {
      host: opt.host.clone(),
      user: opt.user.clone(),
      ssh_port: opt.ssh_port,
      identity_opt: opt.identity_opt.clone(),
      host_key_policy: opt.host_key_policy,
      auth_cfg: opt.auth_cfg.clone(),
      remote_bin: opt.remote_bin.clone(),
      sock: opt.sock.clone(),
      port_cnt: opt.port_cnt,
      daemon_idle_sec: opt.daemon_idle_sec,
      timeout_sec: opt.timeout_sec,
      tcp_only: opt.tcp_only,
      mode: mode.clone(),
    }));
    // The bootstrap control channel is disposable once the session is handed off; the daemon
    // session must never depend on sshd staying alive.
    let _ = ctl.close().await;
    run_connected_client(
      conn,
      SessionIo {
        key,
        srv_udp_li,
        tcp_sa_li,
        stat_ctx,
        reconnect,
      },
      mode,
      opt.predict,
    )
    .await
  })
}

/// Connects directly to an existing daemon UDP/TCP endpoint (`--direct <ADDR> --uuid <HEX>`).
pub fn run_direct_client(opt: DirectClientOpt) -> Result<i32> {
  let key = ObfsKey::from_uuid(opt.uuid);

  Runtime::new()?.block_on(async move {
    let mode = resolve_runtime_mode(
      opt.force_tty,
      opt.disable_tty,
      RequestTty::Auto,
      opt.cmd_li.clone(),
    );

    let (conn, srv_udp_li, tcp_sa_li) = if opt.tcp_only {
      let conn = connect_tcp_path(opt.addr, key, Duration::from_secs(5)).await?;
      (conn, Vec::new(), vec![opt.addr])
    } else {
      let udp = HioUdpLink::bind_with_id(
        SocketAddr::new(
          if opt.addr.is_ipv6() {
            IpAddr::V6(Ipv6Addr::UNSPECIFIED)
          } else {
            IpAddr::V4(Ipv4Addr::UNSPECIFIED)
          },
          0,
        ),
        mpath_link::LinkId(0),
      )?;
      let obfs = ObfsLink::new(HioLink::Udp(udp), key, true);
      let remote = LinkAddr::from_socket_addr(opt.addr);
      let conn = connect_single_path(
        PunchedPath {
          link: obfs,
          remote,
          rtt: Duration::from_millis(2),
        },
        Duration::from_secs(5),
      )
      .await?;
      (conn, vec![remote], Vec::new())
    };
    if !opt.tcp_only {
      spawn_tcp_lane(conn.path_adder(), &tcp_sa_li, key);
    }
    let stat_ctx = PubCtx {
      sock_path: default_sock_path(None),
      uuid: opt.uuid,
      peer: opt.addr.to_string(),
      kind: client_kind(&mode),
      tcp_only: opt.tcp_only,
    };
    run_connected_client(
      conn,
      SessionIo {
        key,
        srv_udp_li,
        tcp_sa_li,
        stat_ctx,
        reconnect: None,
      },
      mode,
      opt.predict,
    )
    .await
  })
}

/// Session phase for status reporting, mirroring the reconnect banner decision.
fn session_phase(conn: &ClientConn, roam: &roam::RoamTracker) -> ClientPhase {
  if !conn.is_established() {
    return ClientPhase::Connecting;
  }
  if roam.reconnecting() || roam.retry_pending() {
    return ClientPhase::Reconnecting;
  }
  ClientPhase::Connected
}

async fn run_connected_client(
  conn: ClientConn,
  io: SessionIo,
  mode: SessionMode,
  predict_mode: PredictMode,
) -> Result<i32> {
  match mode {
    SessionMode::Pty {
      col_cnt,
      row_cnt,
      cmd_li,
    } => {
      run_pty_client(
        conn,
        io,
        (col_cnt, row_cnt),
        predict_mode,
        !cmd_li.is_empty(),
      )
      .await
    }
    SessionMode::Exec { cmd_li: _ } => run_exec_client(conn, io).await,
  }
}

/// Runs an already connected attach transport through the normal session loop.
pub(crate) async fn run_attached_client(
  conn: ClientConn,
  key: ObfsKey,
  uuid: [u8; 16],
  mode: SessionMode,
  predict: PredictMode,
  tcp_only: bool,
) -> Result<i32> {
  let stat_ctx = PubCtx {
    sock_path: default_sock_path(None),
    uuid,
    peer: "attach".to_owned(),
    kind: client_kind(&mode),
    tcp_only,
  };
  run_connected_client(
    conn,
    SessionIo {
      key,
      srv_udp_li: Vec::new(),
      tcp_sa_li: Vec::new(),
      stat_ctx,
      reconnect: None,
    },
    mode,
    predict,
  )
  .await
}

#[cfg(unix)]
fn stdin_is_regular_file() -> bool {
  // SAFETY: inspecting file type of `STDIN_FILENO` without altering descriptor flags.
  unsafe {
    let mut st: stat = zeroed();
    fstat(STDIN_FILENO, &raw mut st) == 0 && (st.st_mode & S_IFMT) == S_IFREG
  }
}

#[cfg(unix)]
async fn read_stdin_blocking_loop(tx: MAsyncTx<mpsc::Ring<Option<Bytes>>>) {
  loop {
    let res = spawn_blocking(|| {
      let mut buf = [0u8; STDIN_READ_BUF];
      let mut stdin = io::stdin().lock();
      match stdin.read(&mut buf) {
        Ok(0) | Err(_) => None,
        Ok(n) => Some(Bytes::copy_from_slice(&buf[..n])),
      }
    })
    .await;
    match res {
      Ok(Some(chunk)) => {
        if tx.send(Some(chunk)).await.is_err() {
          break;
        }
      }
      Ok(None) | Err(_) => {
        let _ = tx.send(None).await;
        break;
      }
    }
  }
}

pub(super) fn spawn_stdin_reader() -> Result<StdinReader> {
  #[cfg(unix)]
  {
    let (tx, rx) = mpsc::bounded_async(128);
    let task = if stdin_is_regular_file() {
      spawn_local(read_stdin_blocking_loop(tx))
    } else {
      spawn_local(async move {
        let mut buf = [0u8; STDIN_READ_BUF];
        loop {
          match wait_raw_fd(STDIN_FILENO, RawPollKind::Read).await {
            Ok(ready) => {
              if !ready.readable && !ready.hup && !ready.err {
                continue;
              }
              let n = loop {
                // SAFETY: `wait_raw_fd` confirmed `STDIN_FILENO` readiness without setting `O_NONBLOCK`.
                let rc =
                  unsafe { read(STDIN_FILENO, buf.as_mut_ptr().cast::<c_void>(), buf.len()) };
                if rc < 0 {
                  let code = io::Error::last_os_error().raw_os_error().unwrap_or(0);
                  if code == EINTR {
                    continue;
                  }
                  if code == EAGAIN || code == EWOULDBLOCK {
                    break isize::MIN;
                  }
                }
                break rc;
              };
              if n == isize::MIN {
                continue;
              }
              if n <= 0 {
                let _ = tx.send(None).await;
                break;
              }
              if tx
                .send(Some(Bytes::copy_from_slice(&buf[..n as usize])))
                .await
                .is_err()
              {
                break;
              }
            }
            Err(_) => {
              read_stdin_blocking_loop(tx).await;
              break;
            }
          }
        }
      })
    };
    Ok((rx, Some(task)))
  }
  #[cfg(not(unix))]
  {
    let (tx, rx) = mpsc::bounded_block_async(128);
    thread::Builder::new()
      .name("bbb-stdin-rx".into())
      .spawn(move || {
        let mut stdin = io::stdin().lock();
        let mut buf = [0u8; STDIN_READ_BUF];
        loop {
          match stdin.read(&mut buf) {
            Ok(0) | Err(_) => {
              let _ = tx.send(None);
              break;
            }
            Ok(n) => {
              if tx.send(Some(Bytes::copy_from_slice(&buf[..n]))).is_err() {
                break;
              }
            }
          }
        }
      })?;
    Ok((rx, None))
  }
}

/// Opens an obfuscated UDP-only connection to `srv_addr` (direct attach fallback).
pub(crate) async fn connect_udp_only(srv_addr: SocketAddr, key: ObfsKey) -> Result<ClientConn> {
  let bind_ip = if srv_addr.is_ipv6() {
    IpAddr::V6(Ipv6Addr::LOCALHOST)
  } else {
    IpAddr::V4(Ipv4Addr::LOCALHOST)
  };
  let udp = HioUdpLink::bind_with_id(SocketAddr::new(bind_ip, 0), mpath_link::LinkId(0))?;
  let obfs = ObfsLink::new(HioLink::Udp(udp), key, true);
  let conn = HioMpConn::connect(
    vec![obfs],
    vec![LinkAddr::from_socket_addr(srv_addr)],
    MpConfig {
      idle_timeout: Duration::ZERO,
      ..Default::default()
    },
  )?;
  conn.wait_established(Duration::from_secs(5)).await?;
  Ok(conn)
}

/// Test helper opening a loopback connection over obfuscated UDP against `srv_addr`.
#[doc(hidden)]
pub async fn connect_direct_test_conn(srv_addr: SocketAddr, key: ObfsKey) -> Result<ClientConn> {
  connect_udp_only(srv_addr, key).await
}

/// Test helper spawning a brand new client UDP socket onto an active `conn` for roaming tests.
#[doc(hidden)]
pub fn roam_client_new_udp(conn: &ClientConn, srv_addr: SocketAddr, key: ObfsKey) -> Result<u16> {
  let bind_ip = if srv_addr.is_ipv6() {
    IpAddr::V6(Ipv6Addr::LOCALHOST)
  } else {
    IpAddr::V4(Ipv4Addr::LOCALHOST)
  };
  let udp = HioUdpLink::bind_with_id(SocketAddr::new(bind_ip, 0), mpath_link::LinkId(0))?;
  let new_port = udp
    .local()
    .to_socket_addr()
    .map_err(|_| Error::Cli("missing udp local port".into()))?
    .port();
  let obfs = ObfsLink::new(HioLink::Udp(udp), key, true);
  conn.add_punched_path(PunchedPath {
    link: obfs,
    remote: LinkAddr::from_socket_addr(srv_addr),
    rtt: Duration::from_millis(5),
  })?;
  Ok(new_port)
}
