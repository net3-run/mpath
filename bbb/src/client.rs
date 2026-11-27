use std::{
  io::{self, Read, Write},
  net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
  path::PathBuf,
  thread,
  time::{Duration, Instant},
};

use bbb_term::{PredictMode, PredictionEngine, Screen, SspClient, StatusBanner, render_ansi};
use bytes::Bytes;
use mpath_boot::{
  BootCfg, BootConn, CLIENT_GLARE_NONCE, PreparedDualPunch, TcpPunchCand, bind_multi_lane_udp_pool,
  boot_mux_client, dial_mux_tcp_any, extract_tcp_addr_li, extract_udp_addr_li,
  inject_peer_hint_into_prepared, obfs_tcp_sim_open, prepare_dual_stack_punch, prepare_tcp_punch,
  roam_obfs_udp,
};
use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_core::{MpConfig, Role, StreamClass};
use mpath_ctl::{ControlChannel, ControlMsg, PeerEndpoint};
use mpath_link::{LinkAddr, LinkId};
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_punch::{DualStackProfile, PunchedPath};
use mpath_qio::{QioLink, QioMpConn, QioUdpLink, SlabPage, dial_mux_tcp};
use mpath_ssh::{RequestTty, SshAuthConfig, SshClient, SshControlChannel, SshTarget, shell_quote};
use qio::{
  Either, Runtime,
  chan::{AsyncRx, mpsc},
  select, spawn_local,
  time::timeout,
};
use uuid::Uuid;

use crate::{
  Error, Result,
  cli::resolve_session_mode,
  ipc::SessionMode,
  proto::{
    BbbSetupAck, BbbSetupReq, BbbTcpPunchAck, BbbTcpPunchReq, ExecFrameDecoder, ExecStreamFrame,
    MSG_BBB_SETUP, MSG_BBB_SETUP_ACK, MSG_BBB_TCP_PUNCH, MSG_BBB_TCP_PUNCH_ACK, decode_vered,
    encode_vered,
  },
  tty::{enter_raw_mode, local_tty_info, stdin_is_tty, stdout_is_tty, watch_window_resize},
};

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(3);
const BANNER_AFTER: Duration = Duration::from_secs(2);
const ROAM_FIRST_WAIT: Duration = Duration::from_secs(2);
const RECONNECT_BACKOFF_SEC_LI: &[u64] = &[2, 3, 5, 8, 10];
const STDIN_READ_BUF: usize = 8192;

type ObfsPunchedPath = PunchedPath<ObfsLink<QioLink, SlabPage>>;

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
  pub port_cnt: u16,
  pub predict: PredictMode,
  pub force_tty: bool,
  pub disable_tty: bool,
  pub cmd_li: Vec<String>,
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
  let uuid = *Uuid::new_v4().as_bytes();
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

    let (boot, srv_udp_li, tcp_sa_li) = boot_ssh_bbb_conn(target, opt, key, mode.clone()).await?;
    let (conn, _boot_race, _) = boot.into_parts();
    run_connected_client(conn, key, mode, opt.predict, srv_udp_li, tcp_sa_li).await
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
    cand_byte_li: encode_codec(&tcp_prep.cand),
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
  let srv_cand: TcpPunchCand = decode_codec(&ack.cand_byte_li)?;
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
/// background punch lanes running for multipath hot-upgrade while closing SSH immediately.
pub async fn boot_ssh_bbb_conn(
  target: &SshTarget,
  opt: &SshClientOpt,
  key: ObfsKey,
  mode: SessionMode,
) -> Result<(
  BootConn<ObfsLink<QioLink, SlabPage>>,
  Vec<LinkAddr>,
  Vec<SocketAddr>,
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
    let prof_bytes = encode_codec(&prep.local_prof);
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

  let server_prof: DualStackProfile = decode_codec(&ack.server_prof_byte_li)?;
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

  // Close SSH immediately once multipath transport is established.
  let _ = ctl.close().await;
  drop(ssh);

  Ok((final_boot, srv_udp_li, tcp_sa_li))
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
    run_connected_client(conn, key, mode, opt.predict, srv_udp_li, tcp_sa_li).await
  })
}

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
    .map(|at| at.saturating_duration_since(now).as_secs_f64().ceil() as u64)
    .unwrap_or(0)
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
  srv_udp_li: Vec<LinkAddr>,
  tcp_sa_li: Vec<SocketAddr>,
  attempt_cnt: u32,
  next_retry_at: Option<Instant>,
  reconnecting: bool,
}

impl RoamTracker {
  fn new(key: ObfsKey, srv_udp_li: Vec<LinkAddr>, tcp_sa_li: Vec<SocketAddr>) -> Self {
    Self {
      key,
      srv_udp_li,
      tcp_sa_li,
      attempt_cnt: 0,
      next_retry_at: None,
      reconnecting: false,
    }
  }

  fn reset(&mut self) {
    self.attempt_cnt = 0;
    self.next_retry_at = None;
    self.reconnecting = false;
  }

  fn status_banner(&mut self, silence: Duration, now: Instant) -> Option<StatusBanner> {
    if silence < BANNER_AFTER {
      return None;
    }
    if self.next_retry_at.is_none() {
      self.next_retry_at = Some(now + ROAM_FIRST_WAIT);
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
    self.next_retry_at.is_some_and(|at| now >= at)
  }

  async fn poll_recovery(&mut self, conn: &QioMpConn<ObfsLink<QioLink, SlabPage>>) {
    self.attempt_cnt = self.attempt_cnt.saturating_add(1);
    self.reconnecting = true;

    let mut recovered_udp = false;
    if !self.srv_udp_li.is_empty() {
      let punched = roam_obfs_udp(&self.srv_udp_li, self.key, Duration::from_millis(800)).await;
      if !punched.is_empty() {
        recovered_udp = !conn.add_punched_path_li(punched).is_empty();
      }
    }

    if !recovered_udp
      && !self.tcp_sa_li.is_empty()
      && let Ok(tcp_path) =
        dial_mux_tcp_any(&self.tcp_sa_li, self.key, Duration::from_millis(1800)).await
    {
      let _ = conn.add_punched_path(tcp_path);
    }

    self.reconnecting = false;
    let wait_sec = reconnect_backoff_sec(self.attempt_cnt);
    self.next_retry_at = Some(Instant::now() + Duration::from_secs(wait_sec));
  }
}

async fn run_connected_client(
  conn: QioMpConn<ObfsLink<QioLink, SlabPage>>,
  key: ObfsKey,
  mode: SessionMode,
  predict_mode: PredictMode,
  srv_udp_li: Vec<LinkAddr>,
  tcp_sa_li: Vec<SocketAddr>,
) -> Result<i32> {
  match mode {
    SessionMode::Pty {
      col_cnt,
      row_cnt,
      cmd_li,
    } => {
      run_pty_client(
        conn,
        key,
        (col_cnt, row_cnt),
        predict_mode,
        srv_udp_li,
        tcp_sa_li,
        !cmd_li.is_empty(),
      )
      .await
    }
    SessionMode::Exec { cmd_li: _ } => run_exec_client(conn, key, srv_udp_li, tcp_sa_li).await,
  }
}

fn spawn_stdin_reader() -> Result<AsyncRx<mpsc::Ring<Option<Bytes>>>> {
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
  Ok(rx)
}

async fn run_pty_client(
  conn: QioMpConn<ObfsLink<QioLink, SlabPage>>,
  key: ObfsKey,
  size: (u16, u16),
  predict_mode: PredictMode,
  srv_udp_li: Vec<LinkAddr>,
  tcp_sa_li: Vec<SocketAddr>,
  print_on_exit: bool,
) -> Result<i32> {
  let (col_cnt, row_cnt) = size;
  let _raw_guard = if stdin_is_tty() {
    Some(enter_raw_mode()?)
  } else {
    None
  };
  let mut stdout = io::stdout();
  let _ = stdout.write_all(b"\x1b[?1049h\x1b[2J\x1b[H");
  let _ = stdout.flush();

  let stdin_rx = spawn_stdin_reader()?;
  let (win_tx, win_rx) = mpsc::bounded_async(16);
  spawn_local(watch_window_resize(win_tx)).detach();

  let mut ssp = SspClient::new(col_cnt, row_cnt);
  let mut pred = PredictionEngine::new(predict_mode);
  let mut prev_view = Screen::new(col_cnt, row_cnt);
  let mut has_prev_view = false;
  let mut ansi_buf = Vec::with_capacity(4096);
  let mut ever_alt_screen = false;
  let mut ctrl_prefix_pending = false;
  let mut last_hb = Instant::now();
  let mut roam = RoamTracker::new(key, srv_udp_li, tcp_sa_li);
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

    // Heartbeat or unacknowledged keystroke retransmission keeps SSP & session alive.
    if now.saturating_duration_since(last_hb) >= HEARTBEAT_INTERVAL
      || ssp.needs_resend(now, Duration::from_millis(120))
    {
      last_hb = now;
      if let Some(pkt) = ssp.build_user_msg(true, now) {
        let _ = conn.try_send_datagram(pkt);
      }
    }

    let silence = now.saturating_duration_since(conn.last_recv_at());
    let mut banner = roam.status_banner(silence, now);
    if roam.due(now) {
      if let Some(ref b) = banner
        && last_banner_text.as_deref() != Some(b.text.as_str())
      {
        last_banner_text = Some(b.text.clone());
      }
      render_to_stdout(
        &mut stdout,
        &mut prev_view,
        &mut has_prev_view,
        &mut ansi_buf,
        ssp.screen(),
        &pred,
        Some(&StatusBanner {
          text: reconnect_banner_text(silence, roam.attempt_cnt + 1, roam.next_retry_at, true, now),
        }),
      );
      roam.poll_recovery(&conn).await;
      let after = Instant::now();
      let after_silence = after.saturating_duration_since(conn.last_recv_at());
      banner = roam.status_banner(after_silence, after);
    }

    // Wait up to 250ms so disconnect countdown banner updates every second.
    let net_fut = conn.recv_datagram();
    let in_fut = select(stdin_rx.recv(), win_rx.recv());
    if let Ok(ev) = timeout(Duration::from_millis(250), select(net_fut, in_fut)).await {
      match ev {
        Either::Left(Some(frag)) => {
          roam.reset();
          banner = None;
          if let Ok(Some(update)) = ssp.on_wire_fragment(&frag) {
            ever_alt_screen |= ssp.screen().is_alt_screen();
            ever_kbd |= ssp.screen().kbd_flags() != 0;
            let now = Instant::now();
            if let Some(ack_pkt) = ssp.build_user_msg(true, now) {
              last_hb = now;
              let _ = conn.try_send_datagram(ack_pkt);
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
        Either::Left(None) => break,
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
            if let Some(pkt) = ssp.build_user_msg(false, now) {
              last_hb = now;
              let _ = conn.try_send_datagram(pkt);
            }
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
        Either::Right(Either::Right(Ok((c, r)))) => {
          let now = Instant::now();
          let _ = ssp.queue_resize(c, r);
          if let Some(pkt) = ssp.build_user_msg(false, now) {
            last_hb = now;
            let _ = conn.try_send_datagram(pkt);
          }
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
  let _ = conn.close().await;
  Ok(exit_code)
}

fn print_primary_screen_lines(stdout: &mut io::Stdout, screen: &Screen) {
  let line_li: Vec<String> = screen
    .active_row_li()
    .iter()
    .map(|row| {
      row
        .cell_li
        .iter()
        .filter(|c| !c.is_wide_cont())
        .map(|c| c.ch)
        .collect::<String>()
        .trim_end()
        .to_string()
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
  key: ObfsKey,
  srv_udp_li: Vec<LinkAddr>,
  tcp_sa_li: Vec<SocketAddr>,
) -> Result<i32> {
  let in_stream = conn.open_stream(StreamClass::Highspeed, true).await?;
  let stdin_rx = spawn_stdin_reader()?;
  let mut stdout = io::stdout();
  let mut stderr = io::stderr();
  let mut decoder = ExecFrameDecoder::default();
  let mut last_hb = Instant::now();
  let mut roam = RoamTracker::new(key, srv_udp_li, tcp_sa_li);
  let mut stdin_done = false;
  let mut exit_code = 0i32;

  loop {
    let now = Instant::now();
    if now.saturating_duration_since(last_hb) >= HEARTBEAT_INTERVAL {
      last_hb = now;
      let _ = conn.try_send_datagram(Bytes::from_static(b"HB"));
    }
    let silence = now.saturating_duration_since(conn.last_recv_at());
    let _ = roam.status_banner(silence, now);
    if roam.due(now) {
      roam.poll_recovery(&conn).await;
    }

    let recv_fut = conn.recv();
    let dgram_fut = conn.recv_datagram();
    if stdin_done {
      if let Ok(ev) = timeout(Duration::from_millis(250), select(recv_fut, dgram_fut)).await {
        match ev {
          Either::Left(Some(chunk)) => {
            roam.reset();
            decoder.push(&chunk.data);
            if let Some(code) = drain_exec_frames(&mut decoder, &mut stdout, &mut stderr)? {
              exit_code = code;
              break;
            }
          }
          Either::Left(None) => break,
          Either::Right(Some(_)) => roam.reset(),
          Either::Right(None) => break,
        }
      }
    } else {
      let in_fut = stdin_rx.recv();
      if let Ok(ev) = timeout(
        Duration::from_millis(250),
        select(recv_fut, select(dgram_fut, in_fut)),
      )
      .await
      {
        match ev {
          Either::Left(Some(chunk)) => {
            roam.reset();
            decoder.push(&chunk.data);
            if let Some(code) = drain_exec_frames(&mut decoder, &mut stdout, &mut stderr)? {
              exit_code = code;
              break;
            }
          }
          Either::Left(None) => break,
          Either::Right(Either::Left(Some(_))) => roam.reset(),
          Either::Right(Either::Left(None)) => break,
          Either::Right(Either::Right(Ok(Some(bytes)))) => {
            let _ = conn
              .send(
                in_stream,
                ExecStreamFrame::Stdin(bytes).encode_bytes(),
                false,
              )
              .await;
          }
          Either::Right(Either::Right(_)) => {
            stdin_done = true;
            let _ = conn
              .send(in_stream, ExecStreamFrame::StdinEof.encode_bytes(), true)
              .await;
          }
        }
      }
    }
  }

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
