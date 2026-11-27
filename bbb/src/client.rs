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
  CLIENT_GLARE_NONCE, bind_multi_lane_udp_pool, boot_bbb_client_with_prep,
  prepare_dual_stack_punch, probe_obfs_udp,
};
use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_core::{MpConfig, Role, StreamClass};
use mpath_ctl::{ControlChannel, ControlMsg, PeerEndpoint, decode_payload, encode_payload_vec};
use mpath_link::{LinkAddr, LinkId};
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_punch::{DualStackProfile, Either, PunchedPath, select2};
use mpath_qio::{QioLink, QioMpConn, QioUdpLink, SlabPage, dial_mux_tcp};
use mpath_ssh::{SshAuthConfig, SshClient, SshControlChannel, SshTarget, shell_quote};
use qio::{
  Runtime,
  chan::{AsyncRx, mpsc},
  spawn_local,
  time::timeout,
};
use uuid::Uuid;

use crate::{
  Error, Result,
  cli::resolve_session_mode,
  ipc::SessionMode,
  proto::{
    BbbSetupAck, BbbSetupReq, ExecFrameDecoder, ExecStreamFrame, MSG_BBB_SETUP, MSG_BBB_SETUP_ACK,
  },
  tty::{enter_raw_mode, local_tty_info, stdin_is_tty, watch_window_resize},
};

const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(3);
const BANNER_AFTER: Duration = Duration::from_secs(2);
const ROAM_UDP_AFTER: Duration = Duration::from_secs(4);
const FALLBACK_TCP_AFTER: Duration = Duration::from_secs(6);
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

fn collect_udp_addrs(prof: &DualStackProfile, peer_hint: Option<IpAddr>) -> Vec<LinkAddr> {
  let mut out = Vec::new();
  for profile in [&prof.v4, &prof.v6, &prof.private_v4, &prof.private_v6]
    .into_iter()
    .flatten()
  {
    for c in &profile.candidate_li {
      if c.addr.port_hint != 0 && !out.contains(&c.addr) {
        out.push(c.addr);
      }
    }
  }
  if out.is_empty()
    && let Some(ip) = peer_hint
  {
    let _ = ip;
  }
  out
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
  let mode_col_row = if opt.force_tty || (in_is_tty && opt.cmd_li.is_empty() && !opt.disable_tty) {
    (80u16, 24u16)
  } else {
    (0u16, 0u16)
  };
  let initial_mode = resolve_session_mode(
    opt.force_tty,
    opt.disable_tty,
    in_is_tty,
    mode_col_row.0,
    mode_col_row.1,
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

    let (conn, srv_udp_li, tcp_sa) = boot_ssh_bbb_conn(target, opt, key, mode.clone()).await?;
    run_connected_client(conn, key, mode, opt.predict, srv_udp_li, tcp_sa).await
  })
}

/// Bootstraps a multipath `QioMpConn` over SSH (`bbb --serve-session`), then immediately
/// closes and drops the SSH connection before returning the live multipath transport.
pub async fn boot_ssh_bbb_conn(
  target: &SshTarget,
  opt: &SshClientOpt,
  key: ObfsKey,
  mode: SessionMode,
) -> Result<(
  QioMpConn<ObfsLink<QioLink, SlabPage>>,
  Vec<LinkAddr>,
  Option<SocketAddr>,
)> {
  let uuid = *key.uuid();
  let ssh = SshClient::connect(target, &opt.auth_cfg).await?;
  let peer_ip = ssh.remote_ip();

  let pool = bind_multi_lane_udp_pool(
    opt.tcp_only,
    usize::from(opt.port_cnt).clamp(1, 8),
    Some(peer_ip),
  )?;
  let prep = prepare_dual_stack_punch(pool, CLIENT_GLARE_NONCE, Some(peer_ip)).await;
  let client_prof_byte_li = encode_prof(&prep.local_prof);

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
      encode_payload_vec(&setup_req)?,
    ))
    .await?;

  let ack_msg = timeout(Duration::from_secs(10), ctl.recv())
    .await
    .map_err(|_| Error::Timeout)??;
  if ack_msg.kind != MSG_BBB_SETUP_ACK {
    return Err(Error::Cli(
      "unexpected setup acknowledgement from server".into(),
    ));
  }
  let ack: BbbSetupAck = decode_payload(&ack_msg.payload)?;
  if !ack.ok {
    return Err(Error::Remote(ack.err_msg));
  }

  // Close SSH immediately once daemon registered session and returned candidates.
  let _ = ctl.close().await;
  drop(ssh);

  let server_prof = decode_prof(&ack.server_prof_byte_li)?;
  let tcp_sa = (ack.tcp_port != 0).then(|| SocketAddr::new(peer_ip, ack.tcp_port));

  let path_li = boot_bbb_client_with_prep(
    prep,
    usize::from(opt.port_cnt),
    opt.tcp_only,
    &server_prof,
    tcp_sa,
    key,
    Duration::from_secs(5),
  )
  .await?;

  let srv_udp_li = collect_udp_addrs(&server_prof, Some(peer_ip));
  let conn = QioMpConn::from_punched(
    Role::Client,
    path_li,
    MpConfig {
      idle_timeout: Duration::ZERO,
      ..Default::default()
    },
  )?;
  conn.wait_established(Duration::from_secs(5)).await?;
  Ok((conn, srv_udp_li, tcp_sa))
}

/// Connects directly to an existing daemon UDP/TCP endpoint (`--direct <ADDR> --uuid <HEX>`).
pub fn run_direct_client(opt: DirectClientOpt) -> Result<i32> {
  let key = ObfsKey::from_uuid(opt.uuid);
  let in_is_tty = stdin_is_tty();
  let mode = resolve_session_mode(
    opt.force_tty,
    opt.disable_tty,
    in_is_tty,
    80,
    24,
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

    let (path_li, srv_udp_li, tcp_sa): (Vec<ObfsPunchedPath>, Vec<LinkAddr>, Option<SocketAddr>) =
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
          Some(opt.addr),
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
          None,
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
    run_connected_client(conn, key, mode, opt.predict, srv_udp_li, tcp_sa).await
  })
}

struct RoamTracker {
  key: ObfsKey,
  srv_udp_li: Vec<LinkAddr>,
  tcp_sa: Option<SocketAddr>,
  last_roam_try: Option<Instant>,
  tried_tcp_for_outage: bool,
}

impl RoamTracker {
  fn new(key: ObfsKey, srv_udp_li: Vec<LinkAddr>, tcp_sa: Option<SocketAddr>) -> Self {
    Self {
      key,
      srv_udp_li,
      tcp_sa,
      last_roam_try: None,
      tried_tcp_for_outage: false,
    }
  }

  fn reset(&mut self) {
    self.last_roam_try = None;
    self.tried_tcp_for_outage = false;
  }

  async fn poll_recovery(
    &mut self,
    conn: &QioMpConn<ObfsLink<QioLink, SlabPage>>,
    silence: Duration,
  ) {
    if silence >= ROAM_UDP_AFTER
      && !self.srv_udp_li.is_empty()
      && self
        .last_roam_try
        .is_none_or(|t| t.elapsed() >= Duration::from_secs(2))
    {
      self.last_roam_try = Some(Instant::now());
      let bind_sa = self
        .srv_udp_li
        .first()
        .and_then(|a| a.to_socket_addr().ok())
        .map(|sa| {
          if sa.is_ipv6() {
            SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0)
          } else {
            SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0)
          }
        });
      if let Some(sa) = bind_sa
        && let Ok(sock_li) = QioUdpLink::bind_pool(sa, 2)
      {
        let punched = probe_obfs_udp(
          sock_li,
          &self.srv_udp_li,
          self.key,
          true,
          Duration::from_millis(800),
          1,
        )
        .await;
        if !punched.is_empty() {
          let _ = conn.add_punched_path_li(punched);
        }
      }
    }

    if silence >= FALLBACK_TCP_AFTER
      && !self.tried_tcp_for_outage
      && let Some(sa) = self.tcp_sa
    {
      self.tried_tcp_for_outage = true;
      if let Ok(tcp_obfs) = dial_mux_tcp(sa, self.key, Duration::from_secs(3)).await {
        let wrapped = ObfsLink::new(QioLink::Tcp(tcp_obfs.into_inner()), self.key, true);
        let _ = conn.add_punched_path(PunchedPath {
          link: wrapped,
          remote: LinkAddr::from_tcp_addr(sa),
          rtt: Duration::from_millis(5),
        });
      }
    }
  }
}

async fn run_connected_client(
  conn: QioMpConn<ObfsLink<QioLink, SlabPage>>,
  key: ObfsKey,
  mode: SessionMode,
  predict_mode: PredictMode,
  srv_udp_li: Vec<LinkAddr>,
  tcp_sa: Option<SocketAddr>,
) -> Result<i32> {
  match mode {
    SessionMode::Pty {
      col_cnt,
      row_cnt,
      cmd_li: _,
    } => {
      run_pty_client(
        conn,
        key,
        col_cnt,
        row_cnt,
        predict_mode,
        srv_udp_li,
        tcp_sa,
      )
      .await
    }
    SessionMode::Exec { cmd_li: _ } => run_exec_client(conn, key, srv_udp_li, tcp_sa).await,
  }
}

fn spawn_stdin_reader() -> AsyncRx<mpsc::Ring<Option<Bytes>>> {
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
    })
    .expect("spawn stdin reader thread");
  rx
}

async fn run_pty_client(
  conn: QioMpConn<ObfsLink<QioLink, SlabPage>>,
  key: ObfsKey,
  col_cnt: u16,
  row_cnt: u16,
  predict_mode: PredictMode,
  srv_udp_li: Vec<LinkAddr>,
  tcp_sa: Option<SocketAddr>,
) -> Result<i32> {
  let _raw_guard = if stdin_is_tty() {
    Some(enter_raw_mode()?)
  } else {
    None
  };
  let mut stdout = io::stdout();
  let _ = stdout.write_all(b"\x1b[?1049h\x1b[2J\x1b[H");
  let _ = stdout.flush();

  let stdin_rx = spawn_stdin_reader();
  let (win_tx, win_rx) = mpsc::bounded_async(16);
  spawn_local(watch_window_resize(win_tx)).detach();

  let mut ssp = SspClient::new(col_cnt, row_cnt);
  let mut pred = PredictionEngine::new(predict_mode);
  let mut prev_view = Screen::new(col_cnt, row_cnt);
  let mut has_prev_view = false;
  let mut ctrl_prefix_pending = false;
  let mut last_hb = Instant::now();
  let mut roam = RoamTracker::new(key, srv_udp_li, tcp_sa);
  let mut exit_code = 0i32;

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
    if silence >= ROAM_UDP_AFTER {
      roam.poll_recovery(&conn, silence).await;
    }

    let banner = if silence >= BANNER_AFTER {
      Some(StatusBanner {
        text: format!("bbb: Last contact {} s ago", silence.as_secs()),
      })
    } else {
      None
    };

    // Wait up to 250ms so disconnect banner updates cleanly.
    let net_fut = conn.recv_datagram();
    let in_fut = select2(stdin_rx.recv(), win_rx.recv());
    if let Ok(ev) = timeout(Duration::from_millis(250), select2(net_fut, in_fut)).await {
      match ev {
        Either::Left(Some(frag)) => {
          roam.reset();
          if let Ok(Some(update)) = ssp.on_wire_fragment(&frag) {
            let now = Instant::now();
            if let Some(ack_pkt) = ssp.build_user_msg(true, now) {
              last_hb = now;
              let _ = conn.try_send_datagram(ack_pkt);
            }
            pred.cull(ssp.screen(), update.echo_ack, now);
            render_to_stdout(
              &mut stdout,
              &mut prev_view,
              &mut has_prev_view,
              ssp.screen(),
              &pred,
              banner.as_ref(),
            );
            if let Some(code) = update.exit_code {
              exit_code = code;
              break;
            }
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
            render_to_stdout(
              &mut stdout,
              &mut prev_view,
              &mut has_prev_view,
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
    } else if banner.is_some() {
      render_to_stdout(
        &mut stdout,
        &mut prev_view,
        &mut has_prev_view,
        ssp.screen(),
        &pred,
        banner.as_ref(),
      );
    }
  }

  let _ = stdout.write_all(b"\x1b[?25h\x1b[0m\x1b[?1049l");
  let _ = stdout.flush();
  let _ = conn.close().await;
  Ok(exit_code)
}

fn render_to_stdout(
  stdout: &mut io::Stdout,
  prev_view: &mut Screen,
  has_prev: &mut bool,
  base: &Screen,
  pred: &PredictionEngine,
  banner_opt: Option<&StatusBanner>,
) {
  let mut next_view = base.clone();
  pred.apply_overlay(&mut next_view, banner_opt, Instant::now());
  let mut ansi = Vec::with_capacity(4096);
  let prev_ref = (*has_prev).then_some(&*prev_view);
  render_ansi(prev_ref, &next_view, &mut ansi);
  if !ansi.is_empty() {
    let _ = stdout.write_all(&ansi);
    let _ = stdout.flush();
  }
  *prev_view = next_view;
  *has_prev = true;
}

async fn run_exec_client(
  conn: QioMpConn<ObfsLink<QioLink, SlabPage>>,
  key: ObfsKey,
  srv_udp_li: Vec<LinkAddr>,
  tcp_sa: Option<SocketAddr>,
) -> Result<i32> {
  let in_stream = conn.open_stream(StreamClass::Highspeed, true).await?;
  let stdin_rx = spawn_stdin_reader();
  let mut stdout = io::stdout();
  let mut stderr = io::stderr();
  let mut decoder = ExecFrameDecoder::default();
  let mut last_hb = Instant::now();
  let mut roam = RoamTracker::new(key, srv_udp_li, tcp_sa);
  let mut stdin_done = false;
  let mut exit_code = 0i32;

  loop {
    let now = Instant::now();
    if now.saturating_duration_since(last_hb) >= HEARTBEAT_INTERVAL {
      last_hb = now;
      let _ = conn.try_send_datagram(Bytes::from_static(b"HB"));
    }
    let silence = now.saturating_duration_since(conn.last_recv_at());
    if silence >= ROAM_UDP_AFTER {
      roam.poll_recovery(&conn, silence).await;
    }

    let recv_fut = conn.recv();
    let dgram_fut = conn.recv_datagram();
    if stdin_done {
      if let Ok(ev) = timeout(Duration::from_millis(250), select2(recv_fut, dgram_fut)).await {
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
        select2(recv_fut, select2(dgram_fut, in_fut)),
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
  conn.wait_established(Duration::from_secs(3)).await?;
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
