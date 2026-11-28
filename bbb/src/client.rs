#[cfg(not(unix))]
use std::thread;
use std::{
  cell::RefCell,
  env,
  future::pending,
  io::{self, Read, Write},
  mem,
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  path::PathBuf,
  rc::Rc,
  time::{Duration, Instant},
};
#[cfg(unix)]
use std::{io::Error as IoError, mem::zeroed};

use bbb_term::{PredictMode, PredictionEngine, Screen, SspClient, StatusBanner, render_ansi};
use bytes::Bytes;
#[cfg(unix)]
use libc::{EAGAIN, EINTR, EWOULDBLOCK, S_IFMT, S_IFREG, STDIN_FILENO, c_void, fstat, read, stat};
use mpath_boot::{
  BootCfg, BootConn, CLIENT_GLARE_NONCE, PreparedDualPunch, TcpPunchCand, bind_multi_lane_udp_pool,
  boot_mux_client, dial_mux_tcp_any, extract_tcp_addr_li, extract_udp_addr_li,
  inject_peer_hint_into_prepared, obfs_tcp_sim_open, prepare_dual_stack_punch, prepare_tcp_punch,
  roam_obfs_udp,
};
use mpath_codec::{decode_exact, encode_to_vec};
use mpath_core::{MpConfig, Role, StreamClass};
use mpath_ctl::{ControlChannel, ControlMsg, PeerEndpoint};
use mpath_link::{LinkAddr, LinkId};
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_punch::{DualStackProfile, PunchedPath};
use mpath_qio::{QioLink, QioMpConn, QioMpPathAdder, QioUdpLink, SlabPage, dial_mux_tcp};
use mpath_ssh::{RequestTty, SshAuthConfig, SshClient, SshControlChannel, SshTarget, shell_quote};
use qio::{
  Either, JoinHandle, Runtime,
  chan::{AsyncRx, MAsyncTx, mpsc},
  select, spawn_local,
  time::{sleep, timeout},
};
#[cfg(unix)]
use qio::{
  spawn_blocking,
  watch::{RawPollKind, wait_raw_fd},
};

use crate::{
  Error, Result,
  cli::resolve_session_mode,
  ipc::{SessionMode, default_sock_path},
  proto::{
    BbbSetupAck, BbbSetupReq, BbbTcpPunchAck, BbbTcpPunchReq, ExecFrameDecoder, ExecStreamFrame,
    MSG_BBB_SETUP, MSG_BBB_SETUP_ACK, MSG_BBB_TCP_PUNCH, MSG_BBB_TCP_PUNCH_ACK, decode_vered,
    encode_vered,
  },
  reconnect::{ReconnectCtx, reconnect_over_ssh, spawn_tcp_lane},
  status::{ClientKind, ClientPhase, ClientPub, PubCtx},
  tty::{
    ClientSignal, enter_raw_mode, local_tty_info, stdin_is_tty, stdout_is_tty, watch_client_resume,
    watch_client_signals,
  },
};

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(3);
const BANNER_AFTER: Duration = Duration::from_secs(2);
/// Silence that starts background roaming; the UI banner keeps its own 2 s delay.
const ROAM_SILENCE_TRIGGER: Duration = Duration::from_millis(600);
/// Head start for UDP before the TCP simultaneous-open race joins in.
const ROAM_TCP_RACE_DELAY: Duration = Duration::from_millis(250);
const RECONNECT_BACKOFF_SEC_LI: &[u64] = &[2, 3, 5, 8, 10];
const STDIN_READ_BUF: usize = 8192;
const ACK_DELAY: Duration = Duration::from_millis(25);
const ACK_COALESCE_FRAMES: u32 = 4;
/// Recovery budgets: a roaming client has no working path, so wait out slow RTTs.
const ROAM_UDP_PUNCH_TIMEOUT: Duration = Duration::from_millis(2500);
const ROAM_TCP_DIAL_TIMEOUT: Duration = Duration::from_secs(4);
/// Ceiling for one full recovery attempt (fast lanes + SSH re-bootstrap + punch).
const ROAM_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(60);
/// Diagnostic hooks for exercising roaming on a healthy network, unset in normal use.
const ROAM_TEST_ENV_SEC: &str = "BBB_ROAM_TEST_SEC";
const ROAM_TEST_ENV_SSH_ONLY: &str = "BBB_ROAM_TEST_SSH_ONLY";

type ObfsPunchedPath = PunchedPath<ObfsLink<QioLink, SlabPage>>;
type StdinReader = (AsyncRx<mpsc::Ring<Option<Bytes>>>, Option<JoinHandle<()>>);

/// Parameters for running an SSH-bootstrapped `bbb` client session.
#[derive(Clone, Debug)]
pub struct SshClientOpt {
  pub user: Option<String>,
  pub host: String,
  pub ssh_port: Option<u16>,
  pub identity_opt: Option<PathBuf>,
  pub host_key_policy: mpath_ssh::HostKeyPolicy,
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

/// Classifies the negotiated session mode for status reporting.
fn client_kind(mode: &SessionMode) -> ClientKind {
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

/// Runs `bbb` against an explicit [`SshTarget`] (shared by CLI and integration tests).
pub fn run_ssh_client_with_target(target: &SshTarget, opt: &SshClientOpt) -> Result<i32> {
  let mut uuid = [0u8; 16];
  getrandom::fill(&mut uuid).map_err(|e| Error::Cli(format!("getrandom failed: {e}")))?;
  let key = ObfsKey::from_uuid(uuid);
  let in_is_tty = stdin_is_tty();
  let out_is_tty = stdout_is_tty();
  let initial_mode = resolve_session_mode(
    opt.force_tty,
    opt.disable_tty,
    target.request_tty,
    in_is_tty,
    out_is_tty,
    (80, 24),
    opt.cmd_li.clone(),
  );

  Runtime::new()?.block_on(async move {
    let tty_info = local_tty_info();
    let col = if tty_info.col > 0 { tty_info.col } else { 80 };
    let row = if tty_info.row > 0 { tty_info.row } else { 24 };
    let mode = match initial_mode {
      SessionMode::Pty { cmd_li, .. } => SessionMode::Pty {
        col_cnt: col,
        row_cnt: row,
        cmd_li,
      },
      SessionMode::Exec { cmd_li } => SessionMode::Exec { cmd_li },
    };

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

async fn tcp_sim_open_over_ctl(
  ctl: &SshControlChannel,
  uuid: [u8; 16],
  peer_ip: IpAddr,
  key: ObfsKey,
) -> Result<BootConn<ObfsLink<QioLink, SlabPage>>> {
  let tcp_prep = prepare_tcp_punch(peer_ip, CLIENT_GLARE_NONCE).await;
  let req = BbbTcpPunchReq {
    uuid,
    peer_visible_ip: Some(peer_ip),
    cand_byte_li: encode_to_vec(&tcp_prep.cand, 256)?,
  };
  ctl
    .send(&ControlMsg::new(MSG_BBB_TCP_PUNCH, 2, encode_vered(&req)?))
    .await?;
  let ack_msg = timeout(Duration::from_secs(6), ctl.recv())
    .await
    .map_err(|_| Error::Timeout)??;
  if ack_msg.kind != MSG_BBB_TCP_PUNCH_ACK {
    return Err(Error::Cli(
      "unexpected tcp punch acknowledgement from server".into(),
    ));
  }
  let ack: BbbTcpPunchAck = decode_vered(&ack_msg.payload)?;
  if !ack.ok {
    return Err(Error::Remote(ack.err_msg));
  }
  let srv_cand: TcpPunchCand = decode_exact(&ack.cand_byte_li)?;
  let (tcp, remote, rtt) = obfs_tcp_sim_open(
    tcp_prep.local_bind,
    &srv_cand.addr_li,
    key,
    true,
    Duration::from_secs(6),
  )
  .await?;
  let path = PunchedPath {
    link: ObfsLink::new(QioLink::Tcp(tcp), key, true),
    remote,
    rtt,
  };
  let conn = QioMpConn::from_punched(
    Role::Client,
    vec![path],
    MpConfig {
      idle_timeout: Duration::ZERO,
      ..Default::default()
    },
  )?;
  conn.wait_established(Duration::from_secs(4)).await?;
  Ok(BootConn::from_conn(conn))
}

fn is_loopback_host(host: &str) -> bool {
  host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// Bootstraps a multipath [`BootConn`] over SSH (`bbb --serve-session`), keeping
/// background punch lanes running for multipath hot-upgrade. The returned control channel is
/// disposable: the caller closes it once the session is handed off, so no sshd child outlives
/// the bootstrap and roaming recovery always re-authenticates from scratch.
pub async fn boot_ssh_bbb_conn(
  target: &SshTarget,
  opt: &SshClientOpt,
  key: ObfsKey,
  mode: SessionMode,
) -> Result<(
  BootConn<ObfsLink<QioLink, SlabPage>>,
  Vec<LinkAddr>,
  Vec<SocketAddr>,
  Rc<SshControlChannel>,
  IpAddr,
)> {
  let uuid = *key.uuid();
  let port_cnt = usize::from(opt.port_cnt).clamp(1, 8);
  let prep_task = if !opt.tcp_only && !is_loopback_host(&target.host) {
    let pool = bind_multi_lane_udp_pool(false, port_cnt, None)?;
    Some(spawn_local(async move {
      prepare_dual_stack_punch(pool, CLIENT_GLARE_NONCE, None).await
    }))
  } else {
    None
  };

  let ssh = SshClient::connect(target, &opt.auth_cfg).await?;
  let peer_ip = ssh.remote_ip();

  let bin_cmd = if opt
    .remote_bin
    .bytes()
    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
  {
    opt.remote_bin.clone()
  } else {
    shell_quote(&opt.remote_bin)
  };
  let mut remote_cmd = format!("{bin_cmd} --serve-session");
  if let Some(ref sock) = opt.sock {
    remote_cmd.push_str(&format!(" --sock {}", shell_quote(&sock.to_string_lossy())));
  }
  remote_cmd.push_str(&format!(
    " --ports {} --daemon-idle {}",
    opt.port_cnt, opt.daemon_idle_sec
  ));

  let chan = ssh.exec(&remote_cmd).await?;
  let ep = PeerEndpoint::ssh(format!("{}@{}", target.user, target.host).as_bytes());
  let ctl = SshControlChannel::handshake(chan, ep, opt.remote_bin.clone()).await?;

  let (prep, client_prof_byte_li) = if opt.tcp_only {
    (
      PreparedDualPunch {
        local_prof: DualStackProfile::default(),
        pub_v4_li: Vec::new(),
        pub_v6_li: Vec::new(),
        priv_v4_li: Vec::new(),
        priv_v6_li: Vec::new(),
      },
      Vec::new(),
    )
  } else {
    let mut prep = match prep_task {
      Some(task) => task.await?,
      None => {
        let pool = bind_multi_lane_udp_pool(false, port_cnt, Some(peer_ip))?;
        prepare_dual_stack_punch(pool, CLIENT_GLARE_NONCE, Some(peer_ip)).await
      }
    };
    inject_peer_hint_into_prepared(&mut prep, peer_ip, CLIENT_GLARE_NONCE);
    let prof_bytes = encode_to_vec(&prep.local_prof, 256)?;
    (prep, prof_bytes)
  };

  let setup_req = BbbSetupReq {
    uuid,
    mode,
    idle_timeout_sec: opt.timeout_sec,
    port_cnt: opt.port_cnt,
    tcp_only: opt.tcp_only,
    peer_visible_ip: Some(peer_ip),
    client_prof_byte_li,
    // First contact with this uuid: nothing to reuse, the daemon owns session creation.
    rebootstrap: false,
  };
  ctl
    .send(&ControlMsg::new(
      MSG_BBB_SETUP,
      1,
      encode_vered(&setup_req)?,
    ))
    .await?;

  let ack_msg = match timeout(Duration::from_secs(10), ctl.recv()).await {
    Ok(Ok(msg)) => msg,
    Ok(Err(err)) => {
      // A version-skewed remote `bbb --serve-session` dies while decoding the setup payload;
      // surface its stderr instead of the opaque channel error.
      let stderr = ctl.stderr_snapshot().await;
      let stderr = stderr.trim();
      let hint = if stderr.is_empty() {
        String::new()
      } else {
        format!("; remote stderr: {stderr}")
      };
      return Err(Error::Remote(format!(
        "remote bbb closed the bootstrap channel before setup ack ({err}){hint}; the remote bbb \
         binary is likely outdated, reinstall it and retry with `bbb --restart <host>`"
      )));
    }
    Err(_) => return Err(Error::Timeout),
  };
  if ack_msg.kind != MSG_BBB_SETUP_ACK {
    return Err(Error::Cli(
      "unexpected setup acknowledgement from server".into(),
    ));
  }
  let ack: BbbSetupAck = decode_vered(&ack_msg.payload)?;
  if !ack.ok {
    return Err(Error::Remote(ack.err_msg));
  }

  let server_prof: DualStackProfile = decode_exact(&ack.server_prof_byte_li)?;
  let srv_udp_li = extract_udp_addr_li(&server_prof);
  let tcp_sa_li = extract_tcp_addr_li(
    &server_prof,
    Some(peer_ip),
    ack.tcp_v4_port,
    ack.tcp_v6_port,
  );
  let boot_cfg = BootCfg {
    port_cnt: usize::from(opt.port_cnt).clamp(1, 8),
    tcp_conn_cnt: 1,
    tcp_only: opt.tcp_only,
    io_timeout: Duration::from_secs(4),
    udp_punch_timeout: Duration::from_millis(2500),
    mp_cfg: MpConfig {
      idle_timeout: Duration::ZERO,
      ..Default::default()
    },
  };

  // Race 4-lane UDP punch (+ direct TCP fallback); keep SSH control channel open until
  // handshake succeeds so asymmetric NATs can fall back cleanly to synchronized TCP sim-open.
  let boot_res = match boot_mux_client(prep, server_prof, &tcp_sa_li, key, &boot_cfg).await {
    Ok(boot) => match boot.conn.wait_established(Duration::from_secs(3)).await {
      Ok(_) => Ok(boot),
      Err(err) => {
        boot.abort_race();
        Err(err.into())
      }
    },
    Err(err) => Err(err),
  };

  let final_boot = match boot_res {
    Ok(boot) => boot,
    Err(_) => {
      if !opt.tcp_only
        && let Ok(tcp_path) = dial_mux_tcp_any(&tcp_sa_li, key, Duration::from_secs(3)).await
        && let Ok(conn) =
          QioMpConn::from_punched(Role::Client, vec![tcp_path], boot_cfg.mp_cfg.clone())
        && conn.wait_established(Duration::from_secs(3)).await.is_ok()
      {
        BootConn::from_conn(conn)
      } else {
        tcp_sim_open_over_ctl(&ctl, uuid, peer_ip, key).await?
      }
    }
  };

  // The control channel stays open: it is the only path that survives when punched UDP dies,
  // and a live channel turns roaming recovery into one round trip instead of a full SSH login.
  Ok((final_boot, srv_udp_li, tcp_sa_li, Rc::new(ctl), peer_ip))
}

/// Connects directly to an existing daemon UDP/TCP endpoint (`--direct <ADDR> --uuid <HEX>`).
pub fn run_direct_client(opt: DirectClientOpt) -> Result<i32> {
  let key = ObfsKey::from_uuid(opt.uuid);
  let in_is_tty = stdin_is_tty();
  let out_is_tty = stdout_is_tty();
  let mode = resolve_session_mode(
    opt.force_tty,
    opt.disable_tty,
    RequestTty::Auto,
    in_is_tty,
    out_is_tty,
    (80, 24),
    opt.cmd_li.clone(),
  );

  Runtime::new()?.block_on(async move {
    let info = local_tty_info();
    let col_cnt = if info.col > 0 { info.col } else { 80 };
    let row_cnt = if info.row > 0 { info.row } else { 24 };
    let mode = match mode {
      SessionMode::Pty { cmd_li, .. } => SessionMode::Pty {
        col_cnt,
        row_cnt,
        cmd_li,
      },
      SessionMode::Exec { cmd_li } => SessionMode::Exec { cmd_li },
    };

    let (path_li, srv_udp_li, tcp_sa_li): (Vec<ObfsPunchedPath>, Vec<LinkAddr>, Vec<SocketAddr>) =
      if opt.tcp_only {
        let tcp = dial_mux_tcp(opt.addr, key, Duration::from_secs(5)).await?;
        let wrapped = ObfsLink::new(QioLink::Tcp(tcp.into_inner()), key, true);
        (
          vec![PunchedPath {
            link: wrapped,
            remote: LinkAddr::from_tcp_addr(opt.addr),
            rtt: Duration::from_millis(2),
          }],
          Vec::new(),
          vec![opt.addr],
        )
      } else {
        let udp = QioUdpLink::bind_with_id(
          SocketAddr::new(
            if opt.addr.is_ipv6() {
              IpAddr::V6(Ipv6Addr::UNSPECIFIED)
            } else {
              IpAddr::V4(Ipv4Addr::UNSPECIFIED)
            },
            0,
          ),
          LinkId(0),
        )?;
        let obfs = ObfsLink::new(QioLink::Udp(udp), key, true);
        let remote = LinkAddr::from_socket_addr(opt.addr);
        (
          vec![PunchedPath {
            link: obfs,
            remote,
            rtt: Duration::from_millis(2),
          }],
          vec![remote],
          Vec::new(),
        )
      };

    let conn = QioMpConn::from_punched(
      Role::Client,
      path_li,
      MpConfig {
        idle_timeout: Duration::ZERO,
        ..Default::default()
      },
    )?;
    conn.wait_established(Duration::from_secs(5)).await?;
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

/// Shown when recovery proves the peer no longer holds this session.
pub const RECONNECT_LOST_TEXT: &str =
  "bbb: 远端会话已不存在（守护进程重启或超时回收），请按 Ctrl-C 后重新连接";

/// One recovery attempt result delivered to the session loop.
const ROAM_DONE_FINISHED: u8 = 0;
const ROAM_DONE_LOST: u8 = 1;

/// Escalating auto-reconnect backoff schedule in seconds after connection silence.
#[must_use]
pub fn reconnect_backoff_sec(attempt_cnt: u32) -> u64 {
  let idx = usize::try_from(attempt_cnt).unwrap_or(usize::MAX);
  *RECONNECT_BACKOFF_SEC_LI
    .get(idx)
    .unwrap_or_else(|| &RECONNECT_BACKOFF_SEC_LI[RECONNECT_BACKOFF_SEC_LI.len() - 1])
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

struct RoamTracker {
  key: ObfsKey,
  /// Last known peer candidates, refreshed by every successful re-bootstrap.
  cand: Rc<RefCell<RoamCand>>,
  /// Present for SSH sessions: the only control channel that survives a hostile network.
  reconnect: Option<Rc<ReconnectCtx>>,
  attempt_cnt: u32,
  next_retry_at: Option<Instant>,
  reconnecting: bool,
  active_task: Option<JoinHandle<()>>,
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
  fn new(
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
      next_retry_at: None,
      reconnecting: false,
      active_task: None,
      force_at: env::var(ROAM_TEST_ENV_SEC)
        .ok()
        .and_then(|raw| raw.parse::<u64>().ok())
        .map(|sec| Instant::now() + Duration::from_secs(sec)),
      skip_cand: env::var_os(ROAM_TEST_ENV_SSH_ONLY).is_some(),
      give_up: false,
    }
  }

  /// Retry counter clamped for snapshot encoding.
  fn attempt_cnt_u16(&self) -> u16 {
    u16::try_from(self.attempt_cnt).unwrap_or(u16::MAX)
  }

  /// Whole seconds until the next scheduled re-punch, `0` when none is pending.
  fn retry_sec(&self) -> u32 {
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

  fn reset(&mut self) {
    if let Some(task) = self.active_task.take() {
      task.abort();
    }
    self.attempt_cnt = 0;
    self.next_retry_at = None;
    self.reconnecting = false;
    self.give_up = false;
  }

  fn status_banner(&mut self, silence: Duration, now: Instant) -> Option<StatusBanner> {
    // Arm recovery as soon as the link is convincingly silent, independently of
    // the friendlier 2 s UI banner. A dead network no longer waits 4 s.
    if self.next_retry_at.is_none() && silence >= ROAM_SILENCE_TRIGGER {
      self.next_retry_at = Some(now);
    }
    if self.give_up {
      return Some(StatusBanner {
        text: RECONNECT_LOST_TEXT.to_owned(),
      });
    }
    if silence < BANNER_AFTER {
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

  fn due(&self, now: Instant) -> bool {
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

  fn start_recovery(
    &mut self,
    adder: QioMpPathAdder<ObfsLink<QioLink, SlabPage>>,
    done_tx: MAsyncTx<mpsc::Ring<u8>>,
  ) {
    if self.reconnecting {
      return;
    }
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
          return;
        }
        // Stale candidates cannot describe a moved client: only a fresh SSH bootstrap can
        // exchange new punch profiles with the peer. This is the path that rescues a session
        // from an expired NAT mapping or a network that silently blocks punched UDP.
        let Some(ctx) = reconnect else {
          return;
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
              let _ = done_tx.send(ROAM_DONE_LOST).await;
              return;
            }
            let _ = adder.add_punched_path_li(mem::take(&mut found.path_li));
            spawn_tcp_lane(adder.clone(), &tcp_sa_li, key);
          }
          Err(err) => log::warn!("bbb roam: ssh re-bootstrap failed: {err}"),
        }
      };
      if timeout(ROAM_ATTEMPT_TIMEOUT, attempt).await.is_err() {
        log::warn!("bbb roam: recovery attempt timed out after {ROAM_ATTEMPT_TIMEOUT:?}");
      }
      let _ = done_tx.send(ROAM_DONE_FINISHED).await;
    }));
  }

  fn on_attempt_finished(&mut self, now: Instant, outcome: u8) {
    self.reconnecting = false;
    if outcome == ROAM_DONE_LOST {
      self.give_up = true;
      self.next_retry_at = None;
      return;
    }
    self.active_task = None;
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
  adder: &QioMpPathAdder<ObfsLink<QioLink, SlabPage>>,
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

/// Transport, diagnostics and roaming handles shared by every session loop.
struct SessionIo {
  key: ObfsKey,
  srv_udp_li: Vec<LinkAddr>,
  tcp_sa_li: Vec<SocketAddr>,
  stat_ctx: PubCtx,
  reconnect: Option<Rc<ReconnectCtx>>,
}

/// Session phase for status reporting, mirroring the reconnect banner decision.
fn session_phase(conn: &QioMpConn<ObfsLink<QioLink, SlabPage>>, roam: &RoamTracker) -> ClientPhase {
  if !conn.is_established() {
    return ClientPhase::Connecting;
  }
  if roam.reconnecting || roam.next_retry_at.is_some() {
    return ClientPhase::Reconnecting;
  }
  ClientPhase::Connected
}

async fn run_connected_client(
  conn: QioMpConn<ObfsLink<QioLink, SlabPage>>,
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

fn spawn_stdin_reader() -> Result<StdinReader> {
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
                  let code = IoError::last_os_error().raw_os_error().unwrap_or(0);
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

async fn run_pty_client(
  conn: QioMpConn<ObfsLink<QioLink, SlabPage>>,
  io: SessionIo,
  size: (u16, u16),
  predict_mode: PredictMode,
  print_on_exit: bool,
) -> Result<i32> {
  let SessionIo {
    key,
    srv_udp_li,
    tcp_sa_li,
    stat_ctx,
    reconnect,
  } = io;
  let (col_cnt, row_cnt) = size;
  let mut raw_guard = if stdin_is_tty() {
    Some(enter_raw_mode()?)
  } else {
    None
  };
  let mut stdout = io::stdout();
  let _ = stdout.write_all(b"\x1b[?1049h\x1b[2J\x1b[H");
  let _ = stdout.flush();

  let (stdin_rx, stdin_task) = spawn_stdin_reader()?;
  let (sig_tx, sig_rx) = mpsc::bounded_async(16);
  let resume_task = spawn_local(watch_client_resume(sig_tx.clone()));
  let sig_task = spawn_local(watch_client_signals(sig_tx));
  let (roam_done_tx, roam_done_rx) = mpsc::bounded_async(8);

  let mut ssp = SspClient::new(col_cnt, row_cnt);
  let mut pred = PredictionEngine::new(predict_mode);
  let mut prev_view = Screen::new(col_cnt, row_cnt);
  let mut has_prev_view = false;
  let mut ansi_buf = Vec::with_capacity(4096);
  let mut ever_alt_screen = false;
  let mut ctrl_prefix_pending = false;
  let mut last_hb = Instant::now();
  let mut ack_pending_since: Option<Instant> = None;
  let mut unacked_frame_cnt = 0u32;
  let mut roam = RoamTracker::new(key, srv_udp_li, tcp_sa_li, reconnect);
  let mut stat_pub = ClientPub::new(stat_ctx);
  let mut last_banner_text: Option<String> = None;
  let mut ever_kbd = false;
  let mut exit_code = 0i32;

  // Notify server immediately on connect so idle/disconnect timers observe client liveness.
  if let Some(pkt) = ssp.build_user_msg(true, Instant::now()) {
    let _ = conn.try_send_datagram(pkt);
  }

  loop {
    let now = Instant::now();
    pred.update_srtt(conn.srtt());
    stat_pub.tick(
      &conn,
      session_phase(&conn, &roam),
      roam.attempt_cnt_u16(),
      roam.retry_sec(),
    );

    // Heartbeat, delayed-ACK expiry, or unacknowledged keystroke retransmission keeps SSP alive.
    let ack_due = ack_pending_since.is_some_and(|s| now.saturating_duration_since(s) >= ACK_DELAY);
    if ack_due
      || now.saturating_duration_since(last_hb) >= HEARTBEAT_INTERVAL
      || ssp.needs_resend(now, Duration::from_millis(120))
    {
      flush_user_msg(
        &conn,
        &mut ssp,
        true,
        now,
        &mut last_hb,
        &mut ack_pending_since,
        &mut unacked_frame_cnt,
      );
    }

    let silence = now.saturating_duration_since(conn.last_recv_at());
    let mut banner = roam.status_banner(silence, now);
    if roam.due(now) {
      roam.start_recovery(conn.path_adder(), roam_done_tx.clone());
      banner = roam.status_banner(silence, now);
      if let Some(ref b) = banner {
        if last_banner_text.as_deref() != Some(b.text.as_str()) {
          last_banner_text = Some(b.text.clone());
        }
        render_to_stdout(
          &mut stdout,
          &mut prev_view,
          &mut has_prev_view,
          &mut ansi_buf,
          ssp.screen(),
          &pred,
          Some(b),
        );
      }
    }

    let wait_dur = ack_pending_since.map_or(Duration::from_millis(250), |since| {
      ACK_DELAY
        .saturating_sub(now.saturating_duration_since(since))
        .clamp(Duration::from_millis(1), Duration::from_millis(250))
    });
    let net_fut = select(conn.recv_datagram(), roam_done_rx.recv());
    let in_fut = select(stdin_rx.recv(), sig_rx.recv());
    if let Ok(ev) = timeout(wait_dur, select(net_fut, in_fut)).await {
      match ev {
        Either::Left(Either::Left(Some(frag))) => {
          roam.reset();
          banner = None;
          if let Ok(Some(update)) = ssp.on_wire_fragment(&frag) {
            ever_alt_screen |= ssp.screen().is_alt_screen();
            ever_kbd |= ssp.screen().kbd_flags() != 0;
            let now = Instant::now();
            unacked_frame_cnt = unacked_frame_cnt.saturating_add(1);
            if ack_pending_since.is_none() {
              ack_pending_since = Some(now);
            }
            if unacked_frame_cnt >= ACK_COALESCE_FRAMES || update.exit_code.is_some() {
              flush_user_msg(
                &conn,
                &mut ssp,
                true,
                now,
                &mut last_hb,
                &mut ack_pending_since,
                &mut unacked_frame_cnt,
              );
            }
            pred.cull(ssp.screen(), update.echo_ack, now);
            last_banner_text = None;
            render_to_stdout(
              &mut stdout,
              &mut prev_view,
              &mut has_prev_view,
              &mut ansi_buf,
              ssp.screen(),
              &pred,
              None,
            );
            if let Some(code) = update.exit_code {
              exit_code = code;
              break;
            }
          } else if last_banner_text.take().is_some() {
            render_to_stdout(
              &mut stdout,
              &mut prev_view,
              &mut has_prev_view,
              &mut ansi_buf,
              ssp.screen(),
              &pred,
              None,
            );
          }
        }
        Either::Left(Either::Left(None)) => break,
        Either::Left(Either::Right(Ok(outcome))) => {
          let now = Instant::now();
          roam.on_attempt_finished(now, outcome);
          // A finished attempt may have installed a fresh path. Send one SSP
          // heartbeat so the peer sees the new lane immediately instead of
          // waiting up to a full 3 s heartbeat interval.
          if outcome == ROAM_DONE_FINISHED {
            flush_user_msg(
              &conn,
              &mut ssp,
              true,
              now,
              &mut last_hb,
              &mut ack_pending_since,
              &mut unacked_frame_cnt,
            );
          }
        }
        Either::Left(Either::Right(Err(_))) => {}
        Either::Right(Either::Left(Ok(Some(raw_bytes)))) => {
          let mut emit_li = Vec::with_capacity(raw_bytes.len());
          let mut quit = false;
          for &b in raw_bytes.as_ref() {
            if ctrl_prefix_pending {
              ctrl_prefix_pending = false;
              match b {
                b'.' => {
                  quit = true;
                  break;
                }
                0x1E => emit_li.push(0x1E),
                other => {
                  emit_li.push(0x1E);
                  emit_li.push(other);
                }
              }
            } else if b == 0x1E {
              ctrl_prefix_pending = true;
            } else {
              emit_li.push(b);
            }
          }
          if quit {
            break;
          }
          if !emit_li.is_empty() {
            let now = Instant::now();
            let seq = ssp.queue_key(&emit_li);
            pred.on_user_bytes(&emit_li, ssp.screen(), seq, now);
            flush_user_msg(
              &conn,
              &mut ssp,
              false,
              now,
              &mut last_hb,
              &mut ack_pending_since,
              &mut unacked_frame_cnt,
            );
            last_banner_text = banner.as_ref().map(|b| b.text.clone());
            render_to_stdout(
              &mut stdout,
              &mut prev_view,
              &mut has_prev_view,
              &mut ansi_buf,
              ssp.screen(),
              &pred,
              banner.as_ref(),
            );
          }
        }
        Either::Right(Either::Left(_)) => break,
        Either::Right(Either::Right(Ok(ClientSignal::Resize(c, r)))) => {
          let now = Instant::now();
          let _ = ssp.queue_resize(c, r);
          // `render_ansi` already emits a full screen redraw when `prev_view` dimensions differ,
          // so keeping `has_prev_view` avoids replaying already-delivered `osc_li` entries.
          flush_user_msg(
            &conn,
            &mut ssp,
            false,
            now,
            &mut last_hb,
            &mut ack_pending_since,
            &mut unacked_frame_cnt,
          );
        }
        Either::Right(Either::Right(Ok(ClientSignal::Redraw))) => {
          if raw_guard.is_some() {
            drop(raw_guard);
            raw_guard = Some(enter_raw_mode()?);
          }
          let _ = stdout.write_all(b"\x1b[?1049h\x1b[2J\x1b[H");
          let _ = stdout.flush();
          let info = local_tty_info();
          if info.col > 0 && info.row > 0 {
            let now = Instant::now();
            let _ = ssp.queue_resize(info.col, info.row);
            flush_user_msg(
              &conn,
              &mut ssp,
              false,
              now,
              &mut last_hb,
              &mut ack_pending_since,
              &mut unacked_frame_cnt,
            );
          }
          // Force `render_ansi` to take `full_redraw` (`prev.cols != next.cols`) while preserving
          // `prev_view.osc_seq` and `bell_cnt` so wake-up redraws do not replay old OSC payloads.
          if has_prev_view {
            prev_view.cols = 0;
          }
          render_to_stdout(
            &mut stdout,
            &mut prev_view,
            &mut has_prev_view,
            &mut ansi_buf,
            ssp.screen(),
            &pred,
            banner.as_ref(),
          );
        }
        Either::Right(Either::Right(Ok(ClientSignal::Terminate))) => {
          if exit_code == 0 {
            exit_code = 143;
          }
          break;
        }
        Either::Right(Either::Right(Err(_))) => {}
      }
    } else if let Some(ref b) = banner {
      if last_banner_text.as_deref() != Some(b.text.as_str()) {
        last_banner_text = Some(b.text.clone());
        render_to_stdout(
          &mut stdout,
          &mut prev_view,
          &mut has_prev_view,
          &mut ansi_buf,
          ssp.screen(),
          &pred,
          Some(b),
        );
      }
    } else if last_banner_text.take().is_some() {
      render_to_stdout(
        &mut stdout,
        &mut prev_view,
        &mut has_prev_view,
        &mut ansi_buf,
        ssp.screen(),
        &pred,
        None,
      );
    }
  }

  resume_task.abort();
  sig_task.abort();
  if let Some(task) = stdin_task {
    task.abort();
  }
  drop(roam);
  let _ = stdout.write_all(
    b"\x1b[?2026l\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b[?1006l\x1b[?1004l\x1b[?2004l\x1b[?1l\x1b>\x1b[>4;0m",
  );
  if ever_kbd {
    let _ = stdout.write_all(b"\x1b[=0;1u");
  }
  let _ = stdout.write_all(b"\x1b[?25h\x1b[0m\x1b[?1049l\x1b[0 q");
  if print_on_exit && !ever_alt_screen && ssp.has_synced() {
    print_primary_screen_lines(&mut stdout, ssp.screen());
  }
  let _ = stdout.flush();
  drop(raw_guard);
  let _ = conn.close().await;
  Ok(exit_code)
}

fn flush_user_msg(
  conn: &QioMpConn<ObfsLink<QioLink, SlabPage>>,
  ssp: &mut SspClient,
  heartbeat: bool,
  now: Instant,
  last_hb: &mut Instant,
  ack_pending_since: &mut Option<Instant>,
  unacked_frame_cnt: &mut u32,
) {
  if let Some(pkt) = ssp.build_user_msg(heartbeat, now) {
    *last_hb = now;
    *ack_pending_since = None;
    *unacked_frame_cnt = 0;
    let _ = conn.try_send_datagram(pkt);
  }
}

fn print_primary_screen_lines(stdout: &mut io::Stdout, screen: &Screen) {
  let line_li: Vec<String> = screen
    .active_row_iter()
    .map(|row| {
      let mut line = String::new();
      for (col_idx, cell) in row.cell_li.iter().enumerate() {
        if cell.is_wide_cont() {
          continue;
        }
        line.push(cell.ch);
        if let Some(gr) = row.gr_at(col_idx as u16) {
          line.push_str(gr);
        }
      }
      line.truncate(line.trim_end().len());
      line
    })
    .collect();
  if let Some(last_idx) = line_li.iter().rposition(|s| !s.is_empty()) {
    for line in &line_li[..=last_idx] {
      let _ = writeln!(stdout, "{line}");
    }
  }
}

fn render_to_stdout(
  stdout: &mut io::Stdout,
  prev_view: &mut Screen,
  has_prev: &mut bool,
  ansi_buf: &mut Vec<u8>,
  base: &Screen,
  pred: &PredictionEngine,
  banner_opt: Option<&StatusBanner>,
) {
  ansi_buf.clear();
  let prev_ref = (*has_prev).then_some(&*prev_view);
  if pred.has_overlay(base, banner_opt) {
    let mut next_view = base.clone();
    pred.apply_overlay(&mut next_view, banner_opt, Instant::now());
    render_ansi(prev_ref, &next_view, ansi_buf);
    *prev_view = next_view;
  } else {
    render_ansi(prev_ref, base, ansi_buf);
    prev_view.clone_from(base);
  }
  if !ansi_buf.is_empty() {
    let _ = stdout.write_all(ansi_buf);
    let _ = stdout.flush();
  }
  *has_prev = true;
}

async fn run_exec_client(
  conn: QioMpConn<ObfsLink<QioLink, SlabPage>>,
  io: SessionIo,
) -> Result<i32> {
  let SessionIo {
    key,
    srv_udp_li,
    tcp_sa_li,
    stat_ctx,
    reconnect,
  } = io;
  let in_stream = conn.open_stream(StreamClass::Highspeed, true).await?;
  let (stdin_rx, stdin_task) = spawn_stdin_reader()?;
  let (sig_tx, sig_rx) = mpsc::bounded_async(8);
  let resume_task = spawn_local(watch_client_resume(sig_tx.clone()));
  let sig_task = spawn_local(watch_client_signals(sig_tx));
  let (roam_done_tx, roam_done_rx) = mpsc::bounded_async(8);

  let mut stdout = io::stdout();
  let mut stderr = io::stderr();
  let mut decoder = ExecFrameDecoder::default();
  let mut last_hb = Instant::now();
  let mut roam = RoamTracker::new(key, srv_udp_li, tcp_sa_li, reconnect);
  let mut stat_pub = ClientPub::new(stat_ctx);
  let mut stdin_done = false;
  let mut exit_code = 0i32;

  loop {
    let now = Instant::now();
    stat_pub.tick(
      &conn,
      session_phase(&conn, &roam),
      roam.attempt_cnt_u16(),
      roam.retry_sec(),
    );
    if now.saturating_duration_since(last_hb) >= HEARTBEAT_INTERVAL {
      last_hb = now;
      let _ = conn.try_send_datagram(Bytes::from_static(b"HB"));
    }
    let silence = now.saturating_duration_since(conn.last_recv_at());
    let _ = roam.status_banner(silence, now);
    if roam.due(now) {
      roam.start_recovery(conn.path_adder(), roam_done_tx.clone());
    }

    let recv_fut = conn.recv();
    let dgram_fut = select(conn.recv_datagram(), roam_done_rx.recv());
    let net_or_roam = select(recv_fut, dgram_fut);
    if stdin_done {
      if let Ok(ev) = timeout(
        Duration::from_millis(250),
        select(net_or_roam, sig_rx.recv()),
      )
      .await
      {
        match ev {
          Either::Left(Either::Left(Some(chunk))) => {
            roam.reset();
            decoder.push(&chunk.data);
            if let Some(code) = drain_exec_frames(&mut decoder, &mut stdout, &mut stderr)? {
              exit_code = code;
              break;
            }
          }
          Either::Left(Either::Left(None)) => break,
          Either::Left(Either::Right(Either::Left(Some(_)))) => roam.reset(),
          Either::Left(Either::Right(Either::Left(None))) => break,
          Either::Left(Either::Right(Either::Right(Ok(outcome)))) => {
            roam.on_attempt_finished(Instant::now(), outcome);
          }
          Either::Left(Either::Right(Either::Right(Err(_)))) => {}
          Either::Right(Ok(ClientSignal::Terminate)) => {
            exit_code = 143;
            break;
          }
          Either::Right(_) => {}
        }
      }
    } else {
      let in_sig = select(stdin_rx.recv(), sig_rx.recv());
      if let Ok(ev) = timeout(Duration::from_millis(250), select(net_or_roam, in_sig)).await {
        match ev {
          Either::Left(Either::Left(Some(chunk))) => {
            roam.reset();
            decoder.push(&chunk.data);
            if let Some(code) = drain_exec_frames(&mut decoder, &mut stdout, &mut stderr)? {
              exit_code = code;
              break;
            }
          }
          Either::Left(Either::Left(None)) => break,
          Either::Left(Either::Right(Either::Left(Some(_)))) => roam.reset(),
          Either::Left(Either::Right(Either::Left(None))) => break,
          Either::Left(Either::Right(Either::Right(Ok(outcome)))) => {
            roam.on_attempt_finished(Instant::now(), outcome);
          }
          Either::Left(Either::Right(Either::Right(Err(_)))) => {}
          Either::Right(Either::Left(Ok(Some(bytes)))) => {
            let _ = conn
              .send(
                in_stream,
                ExecStreamFrame::Stdin(bytes).encode_bytes(),
                false,
              )
              .await;
          }
          Either::Right(Either::Left(_)) => {
            stdin_done = true;
            let _ = conn
              .send(in_stream, ExecStreamFrame::StdinEof.encode_bytes(), true)
              .await;
          }
          Either::Right(Either::Right(Ok(ClientSignal::Terminate))) => {
            exit_code = 143;
            break;
          }
          Either::Right(Either::Right(_)) => {}
        }
      }
    }
  }

  resume_task.abort();
  sig_task.abort();
  if let Some(task) = stdin_task {
    task.abort();
  }
  drop(roam);
  let _ = stdout.flush();
  let _ = stderr.flush();
  let _ = conn.close().await;
  Ok(exit_code)
}

fn drain_exec_frames(
  decoder: &mut ExecFrameDecoder,
  stdout: &mut io::Stdout,
  stderr: &mut io::Stderr,
) -> Result<Option<i32>> {
  while let Some(frame) = decoder.next_frame()? {
    match frame {
      ExecStreamFrame::Stdout(b) => {
        stdout.write_all(&b)?;
        stdout.flush()?;
      }
      ExecStreamFrame::Stderr(b) => {
        stderr.write_all(&b)?;
        stderr.flush()?;
      }
      ExecStreamFrame::Exit(code) => return Ok(Some(code)),
      _ => {}
    }
  }
  Ok(None)
}

/// Test helper opening a loopback connection over obfuscated UDP against `srv_addr`.
pub async fn connect_direct_test_conn(
  srv_addr: SocketAddr,
  key: ObfsKey,
) -> Result<QioMpConn<ObfsLink<QioLink, SlabPage>>> {
  let bind_ip = if srv_addr.is_ipv6() {
    IpAddr::V6(Ipv6Addr::LOCALHOST)
  } else {
    IpAddr::V4(Ipv4Addr::LOCALHOST)
  };
  let udp = QioUdpLink::bind_with_id(SocketAddr::new(bind_ip, 0), LinkId(0))?;
  let obfs = ObfsLink::new(QioLink::Udp(udp), key, true);
  let conn = QioMpConn::connect(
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

/// Test helper spawning a brand new client UDP socket onto an active `conn` for roaming tests.
pub fn roam_client_new_udp(
  conn: &QioMpConn<ObfsLink<QioLink, SlabPage>>,
  srv_addr: SocketAddr,
  key: ObfsKey,
) -> Result<u16> {
  let bind_ip = if srv_addr.is_ipv6() {
    IpAddr::V6(Ipv6Addr::LOCALHOST)
  } else {
    IpAddr::V4(Ipv4Addr::LOCALHOST)
  };
  let udp = QioUdpLink::bind_with_id(SocketAddr::new(bind_ip, 0), LinkId(0))?;
  let new_port = udp
    .local()
    .to_socket_addr()
    .map_err(|_| Error::Cli("missing udp local port".into()))?
    .port();
  let obfs = ObfsLink::new(QioLink::Udp(udp), key, true);
  conn.add_punched_path(PunchedPath {
    link: obfs,
    remote: LinkAddr::from_socket_addr(srv_addr),
    rtt: Duration::from_millis(5),
  })?;
  Ok(new_port)
}
