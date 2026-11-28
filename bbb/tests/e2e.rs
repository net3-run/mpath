#[cfg(unix)]
use std::io::Write;
use std::{
  cell::Cell,
  env, fs,
  iter::repeat_n,
  net::{IpAddr, Ipv4Addr, SocketAddr},
  path::{Path, PathBuf},
  process::{self, Command, Stdio},
  rc::Rc,
  result::Result as StdResult,
  str,
  sync::mpsc::{RecvTimeoutError, channel},
  thread::{self, JoinHandle},
  time::{Duration, Instant},
};

use aes_gcm::{
  Aes256Gcm,
  aead::{AeadInPlace, KeyInit},
};
use aok::{OK, Result, anyhow};
use bbb::{
  cli::{encode_uuid_hex, resolve_session_mode},
  client::{
    SshClientOpt, boot_ssh_bbb_conn, connect_direct_test_conn, reconnect_backoff_sec,
    reconnect_banner_text, roam_client_new_udp,
  },
  daemon::{DaemonCfg, DaemonReadyInfo, run_daemon},
  ipc::{IpcReq, IpcResp, SessionMode, prepare_sock_dir, recv_ipc, send_ipc, stop_daemon},
  proto::{ExecFrameDecoder, ExecStreamFrame},
  pty::{PtyEvent, PtyReactor, PtySpec},
  serve_session::serve_session_over_ctl,
};
use bbb_term::{
  PredictMode, PredictionEngine, Screen, SspClient, SspHost, UserAction, UserMsg, attr,
};
use ctor::ctor;
use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_core::{MpConfig, Role};
use mpath_ctl::{ControlChannel, ControlMsg, Error as CtlError, PeerEndpoint};
use mpath_link::{AsyncLink, LinkAddr};
use mpath_obfs::{ObfsKey, ObfsLink};
use mpath_punch::PunchedPath;
use mpath_qio::{LocalSlabPool, QioLink, QioMpConn, QioMpMux, QioUdpLink, SlabPage, dial_mux_tcp};
use mpath_ssh::{HostKeyPolicy, RequestTty, SshAuthConfig, SshTarget};
use qio::{
  Either, Runtime,
  buf::{AsyncReadRent, WriteRentExt},
  chan::{AsyncRx, MAsyncTx, mpsc, oneshot},
  net::current_net_core,
  select, spawn_local,
  sync::AbortSource,
  tcp::{OwnedReadHalf, TcpListener},
  time::{sleep, timeout},
  uds::UnixStream,
};
use sha2::{Digest, Sha256};
use signature::Signer;
use ssh_encoding::Encode as _;
use ssh_key::{LineEnding, PrivateKey, private::Ed25519Keypair};
use x25519_dalek::{PublicKey as X25519Public, StaticSecret};

#[ctor(unsafe)]
fn init() {
  log_init::init();
}

struct TempDir(PathBuf);

impl TempDir {
  fn new(label: &str) -> Result<Self> {
    let mut rnd = [0u8; 8];
    getrandom::fill(&mut rnd).map_err(|e| anyhow!("getrandom: {e}"))?;
    let id = format!("{:016x}", u64::from_le_bytes(rnd));
    #[cfg(unix)]
    let base = if Path::new("/tmp").is_dir() {
      PathBuf::from("/tmp")
    } else {
      env::temp_dir()
    };
    #[cfg(not(unix))]
    let base = env::temp_dir();
    let short_id = &id[..8];
    let dir = if cfg!(unix) {
      base.join(format!("bbb-{}-{short_id}", process::id()))
    } else {
      base.join(format!("bbb-e2e-{label}-{}-{short_id}", process::id()))
    };
    let _ = label;
    fs::create_dir_all(&dir)?;
    Ok(Self(dir))
  }

  fn path(&self) -> &Path {
    &self.0
  }
}

impl Drop for TempDir {
  fn drop(&mut self) {
    let _ = fs::remove_dir_all(&self.0);
  }
}

fn spawn_test_daemon(
  sock_path: PathBuf,
  daemon_idle_sec: u64,
) -> Result<(DaemonReadyInfo, JoinHandle<bbb::Result<()>>)> {
  let (tx, rx) = channel();
  let sock_c = sock_path.clone();
  let handle = thread::spawn(move || {
    Runtime::new()?.block_on(async move {
      let (ready_tx, ready_rx) = oneshot::channel();
      spawn_local(async move {
        if let Ok(info) = ready_rx.await {
          let _ = tx.send(info);
        }
      })
      .detach();
      run_daemon(
        DaemonCfg {
          sock_path: sock_c,
          port_cnt: 1,
          daemon_idle_sec,
          loopback_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        },
        Some(ready_tx),
      )
      .await
    })
  });
  let info = match rx.recv_timeout(Duration::from_secs(5)) {
    Ok(info) => info,
    Err(RecvTimeoutError::Disconnected) => {
      let res = handle
        .join()
        .map_err(|_| anyhow!("daemon thread panicked before ready"))?;
      return Err(anyhow!(
        "daemon exited before ready on {}: {res:?}",
        sock_path.display()
      ));
    }
    Err(RecvTimeoutError::Timeout) => {
      return Err(anyhow!(
        "daemon startup timed out waiting for {}",
        sock_path.display()
      ));
    }
  };
  Ok((info, handle))
}

async fn ipc_create_session(
  sock_path: &Path,
  uuid: [u8; 16],
  mode: SessionMode,
  idle_timeout_sec: u64,
) -> Result<()> {
  let mut stream = UnixStream::connect(current_net_core(), sock_path).await?;
  send_ipc(
    &mut stream,
    &IpcReq::CreateSession {
      uuid,
      mode,
      idle_timeout_sec,
      peer_visible_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
      client_prof_byte_li: Vec::new(),
      rebootstrap: false,
    },
  )
  .await?;
  match recv_ipc::<IpcResp>(&mut stream).await? {
    IpcResp::SessionCreated { ok: true, .. } => OK,
    IpcResp::SessionCreated { err_msg, .. } => Err(anyhow!("create session failed: {err_msg}")),
    other => Err(anyhow!("unexpected ipc response: {other:?}")),
  }
}

fn screen_text(screen: &Screen) -> String {
  let mut out = String::new();
  for row in screen.active_row_iter() {
    let line: String = row
      .cell_li
      .iter()
      .filter(|c| !c.is_wide_cont())
      .map(|c| c.ch)
      .collect();
    out.push_str(line.trim_end());
    out.push('\n');
  }
  out
}

async fn send_pty_line(
  conn: &QioMpConn<ObfsLink<QioLink, SlabPage>>,
  ssp: &mut SspClient,
  line: &str,
) -> Result<()> {
  let _seq = ssp.queue_key(line.as_bytes());
  if let Some(pkt) = ssp.build_user_msg(false, Instant::now()) {
    conn.send_datagram(pkt).await?;
  }
  OK
}

async fn wait_screen_contains(
  conn: &QioMpConn<ObfsLink<QioLink, SlabPage>>,
  ssp: &mut SspClient,
  needle: &str,
  dur: Duration,
) -> Result<String> {
  let deadline = Instant::now() + dur;
  loop {
    let text = screen_text(ssp.screen());
    if text.contains(needle) {
      return Ok(text);
    }
    let rem = deadline.saturating_duration_since(Instant::now());
    if rem.is_zero() {
      return Err(anyhow!("timed out waiting for '{needle}'; screen:\n{text}"));
    }
    if let Ok(Some(frag)) = timeout(rem.min(Duration::from_millis(100)), conn.recv_datagram()).await
    {
      let _ = ssp.on_wire_fragment(&frag);
    }
    if let Some(hb) = ssp.build_user_msg(true, Instant::now()) {
      let _ = conn.try_send_datagram(hb);
    }
  }
}

fn locate_bbb_bin() -> Result<PathBuf> {
  if let Some(p) = option_env!("CARGO_BIN_EXE_bbb") {
    let pb = PathBuf::from(p);
    if pb.is_file() {
      return Ok(pb);
    }
  }
  let cur = env::current_exe()?;
  let dir = cur.parent().expect("test parent");
  let bin_name = if cfg!(windows) { "bbb.exe" } else { "bbb" };
  let sibling = dir.join(bin_name);
  if sibling.is_file() {
    return Ok(sibling);
  }
  let helper_pat = "_cli_helper";
  if let Ok(rd) = fs::read_dir(dir) {
    for entry in rd.flatten() {
      let path = entry.path();
      if path.is_file()
        && path
          .file_name()
          .and_then(|n| n.to_str())
          .is_some_and(|n| n.contains(helper_pat))
      {
        return Ok(path);
      }
    }
  }
  let alt = dir.parent().unwrap_or(dir).join(bin_name);
  if alt.is_file() {
    return Ok(alt);
  }
  let st = Command::new("cargo")
    .args(["build", "-p", "bbb", "--bin", "bbb"])
    .status()?;
  assert!(st.success());
  Ok(alt)
}

fn pty_wait_dur() -> Duration {
  Duration::from_secs(if cfg!(windows) { 15 } else { 5 })
}

fn pty_sh_mode(col_cnt: u16, row_cnt: u16) -> SessionMode {
  SessionMode::Pty {
    col_cnt,
    row_cnt,
    cmd_li: if cfg!(unix) {
      vec!["sh".to_string()]
    } else {
      Vec::new()
    },
  }
}

#[cfg(unix)]
#[test]
fn daemon_socket_is_private_and_second_instance_is_refused() -> Result<()> {
  use std::os::unix::fs::PermissionsExt;

  let dir = TempDir::new("sock-perm")?;
  let loose = dir.path().join("loose");
  fs::create_dir(&loose)?;
  fs::set_permissions(&loose, fs::Permissions::from_mode(0o777))?;
  prepare_sock_dir(&loose.join("b.sock"))?;
  assert_eq!(
    fs::metadata(&loose)?.permissions().mode() & 0o777,
    0o700,
    "an existing socket directory must be tightened to owner-only"
  );

  let sock = dir.path().join("d.sock");
  let (info, daemon_h) = spawn_test_daemon(sock.clone(), 1)?;
  let mode = fs::metadata(&info.sock_path)?.permissions().mode() & 0o777;
  assert_eq!(mode, 0o600, "daemon socket must be owner-only");

  let second = Runtime::new()?.block_on(run_daemon(
    DaemonCfg {
      sock_path: sock.clone(),
      port_cnt: 1,
      daemon_idle_sec: 1,
      loopback_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
    },
    None,
  ));
  assert!(
    second.is_err(),
    "a second daemon must not replace a live socket"
  );

  let stopped = Runtime::new()?.block_on(stop_daemon(&sock))?;
  assert!(stopped.is_some(), "the live daemon must be stoppable");
  let _ = daemon_h.join();
  OK
}

#[test]
fn e2e_1_single_daemon_3_concurrent_uuid_sessions_shared_port() -> Result<()> {
  let tmp = TempDir::new("3sess")?;
  let sock = tmp.path().join("s");
  let (info, _daemon_h) = spawn_test_daemon(sock.clone(), 2)?;
  assert_eq!(info.udp_port_li.len(), 1);
  let srv_udp_sa = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), info.udp_port_li[0]);

  Runtime::new()?.block_on(async move {
    let uuid0 = [0x11u8; 16];
    let uuid1 = [0x22u8; 16];
    let uuid2 = [0x33u8; 16];

    ipc_create_session(&sock, uuid0, pty_sh_mode(80, 24), 30).await?;
    ipc_create_session(&sock, uuid1, pty_sh_mode(80, 24), 30).await?;
    ipc_create_session(
      &sock,
      uuid2,
      SessionMode::Exec {
        cmd_li: vec![if cfg!(windows) {
          "Write-Output 'exec-s2-isolated'".to_string()
        } else {
          "echo exec-s2-isolated".to_string()
        }],
      },
      30,
    )
    .await?;

    let c0 = connect_direct_test_conn(srv_udp_sa, ObfsKey::from_uuid(uuid0)).await?;
    let c1 = connect_direct_test_conn(srv_udp_sa, ObfsKey::from_uuid(uuid1)).await?;
    let c2 = connect_direct_test_conn(srv_udp_sa, ObfsKey::from_uuid(uuid2)).await?;

    let mut ssp0 = SspClient::new(80, 24);
    let mut ssp1 = SspClient::new(80, 24);

    if cfg!(windows) {
      send_pty_line(
        &c0,
        &mut ssp0,
        "$env:TAG_S0='only_zero'; Write-Output ('S0:' + $env:TAG_S0)\r",
      )
      .await?;
      send_pty_line(
        &c1,
        &mut ssp1,
        "Write-Output ('S1_TAG:' + $env:TAG_S0 + ':end')\r",
      )
      .await?;
    } else {
      send_pty_line(&c0, &mut ssp0, "export TAG_S0=only_zero; echo S0:$TAG_S0\n").await?;
      send_pty_line(&c1, &mut ssp1, "echo S1_TAG:$TAG_S0:end\n").await?;
    }

    wait_screen_contains(&c0, &mut ssp0, "S0:only_zero", pty_wait_dur()).await?;
    let s1_txt = wait_screen_contains(&c1, &mut ssp1, "S1_TAG::end", pty_wait_dur()).await?;
    assert!(
      !s1_txt.contains("only_zero"),
      "pty state leaked across sessions: {s1_txt}"
    );

    let mut dec = ExecFrameDecoder::default();
    let mut got_exec = String::new();
    let mut got_code = None;
    let deadline = Instant::now() + pty_wait_dur();
    while Instant::now() < deadline && got_code.is_none() {
      if let Ok(Some(ch)) = timeout(Duration::from_millis(200), c2.recv()).await {
        dec.push(&ch.data);
        while let Some(f) = dec.next_frame()? {
          match f {
            ExecStreamFrame::Stdout(b) => got_exec.push_str(&String::from_utf8_lossy(&b)),
            ExecStreamFrame::Exit(code) => got_code = Some(code),
            _ => {}
          }
        }
      }
    }
    assert!(got_exec.contains("exec-s2-isolated"), "got={got_exec:?}");
    assert_eq!(got_code, Some(0));

    let _ = (c0.close().await, c1.close().await, c2.close().await);
    OK
  })
}

#[test]
fn e2e_2_heartbeat_keepalive_disconnect_timeout_and_daemon_idle_exit() -> Result<()> {
  let tmp = TempDir::new("idle")?;
  let sock = tmp.path().join("s");
  let (info, daemon_h) = spawn_test_daemon(sock.clone(), 1)?;
  let srv_udp_sa = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), info.udp_port_li[0]);

  Runtime::new()?.block_on(async {
    let uuid = [0x44u8; 16];
    ipc_create_session(&sock, uuid, pty_sh_mode(80, 24), 1).await?;

    let conn = connect_direct_test_conn(srv_udp_sa, ObfsKey::from_uuid(uuid)).await?;
    let mut ssp = SspClient::new(80, 24);

    // Send ONLY empty heartbeats every 200ms (zero keyboard input) for 1.4s (> 1s timeout).
    for _ in 0..7 {
      sleep(Duration::from_millis(200)).await;
      if let Some(hb) = ssp.build_user_msg(true, Instant::now()) {
        conn.send_datagram(hb).await?;
      }
    }
    // Session MUST still be alive!
    let cmd = if cfg!(windows) {
      "Write-Output ('hb-' + 'kept' + '-alive')\r"
    } else {
      "echo hb-$(echo kept)-alive\n"
    };
    send_pty_line(&conn, &mut ssp, cmd).await?;
    wait_screen_contains(&conn, &mut ssp, "hb-kept-alive", pty_wait_dur()).await?;

    // Now drop connection so heartbeats stop: server should clean up session (~1s) and then exit daemon (~1s).
    drop(conn);
    OK
  })?;

  // Wait up to 6s for daemon idle auto-exit and socket cleanup.
  let deadline = Instant::now() + Duration::from_secs(6);
  while sock.exists() && Instant::now() < deadline {
    thread::sleep(Duration::from_millis(100));
  }
  assert!(
    !sock.exists(),
    "daemon socket should be unlinked on 0-session idle exit"
  );
  let daemon_res = daemon_h
    .join()
    .map_err(|_| anyhow!("daemon thread panicked"))?;
  daemon_res?;
  OK
}

#[test]
fn e2e_3_udp_port_roaming_1rtt_preserves_shell_context() -> Result<()> {
  let tmp = TempDir::new("roam")?;
  let sock = tmp.path().join("s");
  let (info, _daemon_h) = spawn_test_daemon(sock.clone(), 1)?;
  let srv_udp_sa = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), info.udp_port_li[0]);

  Runtime::new()?.block_on(async {
    let uuid = [0x55u8; 16];
    let key = ObfsKey::from_uuid(uuid);
    ipc_create_session(&sock, uuid, pty_sh_mode(80, 24), 30).await?;

    let conn = connect_direct_test_conn(srv_udp_sa, key).await?;
    let mut ssp = SspClient::new(80, 24);

    if cfg!(windows) {
      send_pty_line(&conn, &mut ssp, "$env:ROAM_CTX='preserved77'\r").await?;
    } else {
      send_pty_line(&conn, &mut ssp, "export ROAM_CTX=preserved77\n").await?;
    }
    sleep(Duration::from_millis(if cfg!(windows) { 500 } else { 150 })).await;

    // Simulate client network change onto a brand new random local UDP port.
    let new_port = roam_client_new_udp(&conn, srv_udp_sa, key)?;
    assert_ne!(new_port, 0);

    let check_cmd = if cfg!(windows) {
      "Write-Output ('check:' + $env:ROAM_CTX)\r"
    } else {
      "echo check:$ROAM_CTX\n"
    };
    send_pty_line(&conn, &mut ssp, check_cmd).await?;
    wait_screen_contains(&conn, &mut ssp, "check:preserved77", pty_wait_dur()).await?;
    conn.close().await?;
    OK
  })
}

#[test]
fn e2e_4_udp_blocked_falls_back_to_shared_tcp() -> Result<()> {
  let tmp = TempDir::new("tcp")?;
  let sock = tmp.path().join("s");
  let (info, _daemon_h) = spawn_test_daemon(sock.clone(), 1)?;
  let srv_tcp_sa = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), info.tcp_port);

  Runtime::new()?.block_on(async {
    let uuid = [0x66u8; 16];
    let key = ObfsKey::from_uuid(uuid);
    ipc_create_session(&sock, uuid, pty_sh_mode(80, 24), 30).await?;

    // Pure TCP attach to daemon shared TCP listener (simulating total UDP firewall drop).
    let tcp_obfs = dial_mux_tcp(srv_tcp_sa, key, Duration::from_secs(3)).await?;
    let wrapped = ObfsLink::new(QioLink::Tcp(tcp_obfs.into_inner()), key, true);
    let conn = QioMpConn::from_punched(
      Role::Client,
      vec![PunchedPath {
        link: wrapped,
        remote: LinkAddr::from_tcp_addr(srv_tcp_sa),
        rtt: Duration::from_millis(2),
      }],
      MpConfig {
        idle_timeout: Duration::ZERO,
        ..Default::default()
      },
    )?;
    conn.wait_established(Duration::from_secs(5)).await?;

    let mut ssp = SspClient::new(80, 24);
    let cmd = if cfg!(windows) {
      "Write-Output ('shared-' + 'tcp' + '-works')\r"
    } else {
      "echo shared-$(echo tcp)-works\n"
    };
    send_pty_line(&conn, &mut ssp, cmd).await?;
    wait_screen_contains(&conn, &mut ssp, "shared-tcp-works", pty_wait_dur()).await?;
    conn.close().await?;
    OK
  })
}

#[test]
fn e2e_5_lossy_15pct_150ms_ssp_prediction_and_ctrl_c() -> Result<()> {
  Runtime::new()?.block_on(async {
    let srv_udp = QioUdpLink::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))?;
    let srv_addr = *srv_udp.local();
    let srv_sa = srv_addr.to_socket_addr().map_err(|_| anyhow!("bad sa"))?;

    let proxy_sock = QioUdpLink::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))?;
    let proxy_sa = proxy_sock
      .local()
      .to_socket_addr()
      .map_err(|_| anyhow!("bad proxy sa"))?;

    let key = ObfsKey::from_uuid([0x77u8; 16]);
    let mux = QioMpMux::new(vec![srv_udp], Vec::new())?;
    let srv_handle = mux.register(
      key,
      MpConfig {
        idle_timeout: Duration::ZERO,
        ..Default::default()
      },
    )?;

    let reactor = PtyReactor::new()?;
    let cmd_li: Vec<String> = if cfg!(unix) {
      vec!["sh".to_string()]
    } else {
      Vec::new()
    };
    let mut pty = reactor.spawn(&PtySpec {
      col_cnt: 80,
      row_cnt: 24,
      term: "xterm-256color",
      cmd_li: &cmd_li,
    })?;
    let pty_task = spawn_local(async move {
      let mut host = SspHost::new(80, 24);
      loop {
        match timeout(
          Duration::from_millis(12),
          select(srv_handle.recv_datagram(), pty.recv()),
        )
        .await
        {
          Ok(Either::Left(Some(raw))) => {
            let mut r = Reader::new(&raw);
            if let Ok(msg) = UserMsg::decode(&mut r) {
              for act in host.on_user_msg(&msg, Instant::now()) {
                match act {
                  UserAction::Input(b) => {
                    let _ = pty.write(&b);
                  }
                  UserAction::Resize { col_cnt, row_cnt } => {
                    let _ = pty.resize(col_cnt, row_cnt);
                  }
                }
              }
            }
          }
          Ok(Either::Right(Some(PtyEvent::Output(b)))) => {
            let _ = host.push_pty_bytes(&b, Instant::now());
          }
          Ok(Either::Left(None)) | Ok(Either::Right(Some(PtyEvent::Exit(_)) | None)) => {
            break;
          }
          Err(_) => {}
        }
        for frag in host.poll_frame_li(Instant::now(), 1100, false) {
          let _ = srv_handle.try_send_datagram(frag);
        }
      }
    });

    // Lossy 15% drop + 150ms RTT UDP relay task.
    let cli_sa_cell = Rc::new(Cell::new(None::<SocketAddr>));
    let pool = LocalSlabPool::new(16);
    let proxy_rc = Rc::new(proxy_sock);
    let proxy_stop = Rc::new(AbortSource::new());
    let stop_c = Rc::clone(&proxy_stop);
    let cli_sa_c = Rc::clone(&cli_sa_cell);
    let proxy_rx = spawn_local(async move {
      let mut rng = 0x1234_5678_9ABC_DEF0u64;
      loop {
        let Some(page) = pool.take_for(2048) else {
          break;
        };
        let res_pair = match select(stop_c.aborted(), proxy_rc.recv_from(page)).await {
          Either::Left(()) => break,
          Either::Right(p) => p,
        };
        let (Ok((n, src)), mut page) = res_pair else {
          pool.put(res_pair.1);
          break;
        };
        page.truncate(n);
        let Ok(src_sa) = src.to_socket_addr() else {
          pool.put(page);
          continue;
        };
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        // Inject 15% packet loss on non-handshake packets; keep initial handshake reliable to measure SSP recovery cleanly.
        let drop_pkt = (rng % 100) < 15 && cli_sa_c.get().is_some();
        if drop_pkt {
          pool.put(page);
          continue;
        }
        let target = if src_sa == srv_sa {
          let Some(csa) = cli_sa_c.get() else {
            pool.put(page);
            continue;
          };
          LinkAddr::from_socket_addr(csa)
        } else {
          cli_sa_c.set(Some(src_sa));
          srv_addr
        };
        let link_c = Rc::clone(&proxy_rc);
        spawn_local(async move {
          sleep(Duration::from_millis(75)).await;
          let _ = link_c.send_to(&target, page).await;
        })
        .detach();
      }
    });

    let cli = connect_direct_test_conn(proxy_sa, key).await?;
    let mut ssp = SspClient::new(80, 24);
    let mut pred = PredictionEngine::new(PredictMode::Adaptive);
    pred.update_srtt(Duration::from_millis(160));
    assert!(pred.is_active());

    // Local echo prediction appears immediately while network has 150ms delay + 15% loss.
    let seq = ssp.queue_key(b"xyz");
    pred.on_user_bytes(b"xyz", ssp.screen(), seq, Instant::now());
    let mut view = ssp.screen().clone();
    pred.apply_overlay(&mut view, None, Instant::now());
    let row0: String = view.row(0).cell_li.iter().take(3).map(|c| c.ch).collect();
    assert_eq!(row0, "xyz");
    assert_ne!(view.row(0).cell_li[0].attr & attr::UNDERLINE, 0);

    // End the dummy `xyz` line and verify Ctrl-C interrupts noisy output without HoL stalling.
    let spam_cmd = if cfg!(windows) {
      "\rwhile ($true) { Write-Output ('SPAM:' + 'line') }\r"
    } else {
      "\x15while true; do echo SPAM:$(echo line); done\n"
    };
    send_pty_line(&cli, &mut ssp, spam_cmd).await?;
    wait_screen_contains(&cli, &mut ssp, "SPAM:line", pty_wait_dur()).await?;
    let after_cmd = if cfg!(windows) {
      "\x03\rWrite-Output ('after-' + 'ctrlc' + '-ok')\r"
    } else {
      "\x03\necho after-$(echo ctrlc)-ok\n"
    };
    send_pty_line(&cli, &mut ssp, after_cmd).await?;
    wait_screen_contains(
      &cli,
      &mut ssp,
      "after-ctrlc-ok",
      Duration::from_secs(if cfg!(windows) { 15 } else { 8 }),
    )
    .await?;

    proxy_stop.abort();
    let _ = proxy_rx.await;
    cli.close().await?;
    pty_task.abort();
    OK
  })
}

struct MockSshBuf(Vec<u8>);

impl MockSshBuf {
  fn with_msg(tag: u8) -> Self {
    Self(vec![tag])
  }
  fn u32(&mut self, v: u32) {
    self.0.extend_from_slice(&v.to_be_bytes());
  }
  fn bool(&mut self, v: bool) {
    self.0.push(u8::from(v));
  }
  fn bytes(&mut self, b: &[u8]) {
    self.u32(u32::try_from(b.len()).unwrap_or(0));
    self.0.extend_from_slice(b);
  }
  fn str(&mut self, s: &str) {
    self.bytes(s.as_bytes());
  }
  fn mpint(&mut self, raw: &[u8]) {
    let mut s = raw;
    while s.first() == Some(&0) {
      s = &s[1..];
    }
    if s.is_empty() {
      self.u32(0);
    } else if (s[0] & 0x80) != 0 {
      self.u32(u32::try_from(s.len() + 1).unwrap_or(0));
      self.0.push(0);
      self.0.extend_from_slice(s);
    } else {
      self.bytes(s);
    }
  }
}

struct MockReader<'a>(&'a [u8]);
impl<'a> MockReader<'a> {
  fn u32(&mut self) -> u32 {
    let v = u32::from_be_bytes(self.0[..4].try_into().expect("u32"));
    self.0 = &self.0[4..];
    v
  }
  fn bool(&mut self) -> bool {
    let v = self.0[0] != 0;
    self.0 = &self.0[1..];
    v
  }
  fn bytes(&mut self) -> &'a [u8] {
    let n = self.u32() as usize;
    let out = &self.0[..n];
    self.0 = &self.0[n..];
    out
  }
  fn str(&mut self) -> &'a str {
    str::from_utf8(self.bytes()).expect("utf8")
  }
}

struct MockGcm {
  enabled: bool,
  key: [u8; 32],
  iv: [u8; 12],
  seq: u64,
}
impl MockGcm {
  fn none() -> Self {
    Self {
      enabled: false,
      key: [0; 32],
      iv: [0; 12],
      seq: 0,
    }
  }
  fn nonce(&self) -> [u8; 12] {
    let mut n = self.iv;
    let lo = u64::from_be_bytes(n[4..12].try_into().expect("iv"));
    n[4..12].copy_from_slice(&lo.wrapping_add(self.seq).to_be_bytes());
    n
  }
  fn seal(&mut self, payload: &[u8]) -> Vec<u8> {
    if !self.enabled {
      let mut pad_len = 8 - ((5 + payload.len()) % 8);
      if pad_len < 4 {
        pad_len += 8;
      }
      let pkt_len = 1 + payload.len() + pad_len;
      let mut out = Vec::with_capacity(4 + pkt_len);
      out.extend_from_slice(&u32::try_from(pkt_len).unwrap_or(0).to_be_bytes());
      out.push(pad_len as u8);
      out.extend_from_slice(payload);
      out.extend(repeat_n(0u8, pad_len));
      self.seq += 1;
      return out;
    }
    let mut pad_len = 16 - ((1 + payload.len()) % 16);
    if pad_len < 4 {
      pad_len += 16;
    }
    let pkt_len = u32::try_from(1 + payload.len() + pad_len).unwrap_or(0);
    let aad = pkt_len.to_be_bytes();
    let mut pt = Vec::with_capacity(pkt_len as usize);
    pt.push(pad_len as u8);
    pt.extend_from_slice(payload);
    pt.extend(repeat_n(0u8, pad_len));
    let c = Aes256Gcm::new_from_slice(&self.key).expect("aes");
    let tag = c
      .encrypt_in_place_detached(&self.nonce().into(), &aad, &mut pt)
      .expect("seal");
    self.seq += 1;
    let mut out = Vec::with_capacity(4 + pt.len() + 16);
    out.extend_from_slice(&aad);
    out.extend_from_slice(&pt);
    out.extend_from_slice(&tag);
    out
  }
  async fn read_pkt(&mut self, rd: &mut OwnedReadHalf, stash: &mut Vec<u8>) -> Option<Vec<u8>> {
    let need_min = 4;
    while stash.len() < need_min {
      let (r, b) = rd.read(Vec::with_capacity(2048)).await;
      let Ok(n) = r else { return None };
      if n == 0 {
        return None;
      }
      stash.extend_from_slice(&b[..n]);
    }
    let pkt_len = u32::from_be_bytes(stash[..4].try_into().expect("len")) as usize;
    let total = 4 + pkt_len + if self.enabled { 16 } else { 0 };
    while stash.len() < total {
      let (r, b) = rd.read(Vec::with_capacity(2048)).await;
      let Ok(n) = r else { return None };
      if n == 0 {
        return None;
      }
      stash.extend_from_slice(&b[..n]);
    }
    let frame: Vec<u8> = stash.drain(..total).collect();
    if !self.enabled {
      let pad = usize::from(frame[4]);
      self.seq += 1;
      return Some(frame[5..4 + pkt_len - pad].to_vec());
    }
    let aad: [u8; 4] = frame[..4].try_into().expect("aad");
    let mut ct = frame[4..4 + pkt_len].to_vec();
    let tag: [u8; 16] = frame[4 + pkt_len..].try_into().expect("tag");
    let c = Aes256Gcm::new_from_slice(&self.key).expect("aes");
    c.decrypt_in_place_detached(&self.nonce().into(), &aad, &mut ct, (&tag).into())
      .ok()?;
    self.seq += 1;
    let pad = usize::from(ct[0]);
    Some(ct[1..ct.len() - pad].to_vec())
  }
}

fn derive_kex(k: &[u8], h: &[u8; 32], tag: u8, sid: &[u8; 32], need: usize) -> Vec<u8> {
  let mut out = Vec::new();
  let mut d = {
    let mut s = Sha256::new();
    s.update(k);
    s.update(h);
    s.update([tag]);
    s.update(sid);
    s.finalize().to_vec()
  };
  out.extend_from_slice(&d);
  while out.len() < need {
    let mut s = Sha256::new();
    s.update(k);
    s.update(h);
    s.update(&out);
    d = s.finalize().to_vec();
    out.extend_from_slice(&d);
  }
  out.truncate(need);
  out
}

struct ChannelCtl {
  ep: PeerEndpoint,
  tx: MAsyncTx<mpsc::Ring<Option<ControlMsg>>>,
  rx: AsyncRx<mpsc::Ring<StdResult<ControlMsg, CtlError>>>,
}

impl ControlChannel for ChannelCtl {
  fn remote_endpoint(&self) -> &PeerEndpoint {
    &self.ep
  }
  async fn send(&self, msg: &ControlMsg) -> mpath_ctl::Result<()> {
    self
      .tx
      .send(Some(msg.clone()))
      .await
      .map_err(|_| CtlError::Closed)
  }
  async fn recv(&self) -> mpath_ctl::Result<ControlMsg> {
    self.rx.recv().await.map_err(|_| CtlError::Closed)?
  }
  async fn close(&self) -> mpath_ctl::Result<()> {
    let _ = self.tx.try_send(None);
    Ok(())
  }
}

#[test]
fn e2e_6_embedded_ssh_bootstrap_closes_ssh_and_pty_continues() -> Result<()> {
  let tmp = TempDir::new("ssh-e2e")?;
  let sock = tmp.path().join("s");
  let (_info, _daemon_h) = spawn_test_daemon(sock.clone(), 1)?;

  let cli_key = PrivateKey::from(Ed25519Keypair::from_seed(&[3u8; 32]));
  let srv_key = PrivateKey::from(Ed25519Keypair::from_seed(&[4u8; 32]));
  let cli_key_path = tmp.path().join("id_ed25519");
  fs::write(
    &cli_key_path,
    cli_key.to_openssh(LineEnding::LF)?.as_bytes(),
  )?;
  let expect_pub = cli_key.public_key().clone();

  Runtime::new()?.block_on(async move {
    let listener = TcpListener::bind(
      current_net_core(),
      SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
    )?;
    let ssh_port = listener.local_addr()?.port();
    let ssh_closed = Rc::new(Cell::new(false));
    let ssh_closed_c = Rc::clone(&ssh_closed);
    let sock_c = sock.clone();

    spawn_local(async move {
      let Ok((stream, _)) = listener.accept().await else {
        return;
      };
      let (mut rd, mut wr) = stream.into_split();
      let vs = "SSH-2.0-bbb_e2e_1.0";
      let _ = wr.write_all(format!("{vs}\r\n").into_bytes()).await;
      let mut stash = Vec::new();
      let vc = loop {
        if let Some(pos) = stash.iter().position(|&b| b == b'\n') {
          let line: Vec<u8> = stash.drain(..=pos).collect();
          break str::from_utf8(&line)
            .expect("utf8")
            .trim_end_matches(&['\r', '\n'][..])
            .to_string();
        }
        let (r, b) = rd.read(Vec::with_capacity(1024)).await;
        let Ok(n) = r else { return };
        stash.extend_from_slice(&b[..n]);
      };
      let mut in_c = MockGcm::none();
      let mut out_c = MockGcm::none();
      let mut is_b = MockSshBuf::with_msg(20);
      is_b.0.extend_from_slice(&[7u8; 16]);
      is_b.str("curve25519-sha256,kex-strict-s-v00@openssh.com");
      is_b.str("ssh-ed25519");
      is_b.str("aes256-gcm@openssh.com");
      is_b.str("aes256-gcm@openssh.com");
      is_b.str("hmac-sha2-256");
      is_b.str("hmac-sha2-256");
      is_b.str("none");
      is_b.str("none");
      is_b.str("");
      is_b.str("");
      is_b.bool(false);
      is_b.u32(0);
      let _ = wr.write_all(out_c.seal(&is_b.0)).await;
      let Some(ic) = in_c.read_pkt(&mut rd, &mut stash).await else {
        return;
      };
      let Some(init) = in_c.read_pkt(&mut rd, &mut stash).await else {
        return;
      };
      let qc = MockReader(&init[1..]).bytes().to_vec();
      let eph = StaticSecret::from([9u8; 32]);
      let qs = *X25519Public::from(&eph).as_bytes();
      let sh = eph.diffie_hellman(&X25519Public::from(
        <[u8; 32]>::try_from(qc.as_slice()).expect("qc"),
      ));
      let mut kmp = MockSshBuf(Vec::new());
      kmp.mpint(sh.as_bytes());
      let ks = srv_key.public_key().to_bytes().expect("ks");
      let mut hb = MockSshBuf(Vec::new());
      hb.str(&vc);
      hb.str(vs);
      hb.bytes(&ic);
      hb.bytes(&is_b.0);
      hb.bytes(&ks);
      hb.bytes(&qc);
      hb.bytes(&qs);
      hb.0.extend_from_slice(&kmp.0);
      let h: [u8; 32] = Sha256::digest(&hb.0).into();
      let sig = srv_key.try_sign(&h).expect("sig");
      let mut sb = Vec::new();
      let _ = sig.encode(&mut sb);
      let mut rep = MockSshBuf::with_msg(31);
      rep.bytes(&ks);
      rep.bytes(&qs);
      rep.bytes(&sb);
      let _ = wr.write_all(out_c.seal(&rep.0)).await;
      let _ = wr.write_all(out_c.seal(&[21])).await;
      let _ = in_c.read_pkt(&mut rd, &mut stash).await;
      out_c = MockGcm {
        enabled: true,
        key: derive_kex(&kmp.0, &h, b'D', &h, 32).try_into().expect("k"),
        iv: derive_kex(&kmp.0, &h, b'B', &h, 12).try_into().expect("iv"),
        seq: 0,
      };
      in_c = MockGcm {
        enabled: true,
        key: derive_kex(&kmp.0, &h, b'C', &h, 32).try_into().expect("k"),
        iv: derive_kex(&kmp.0, &h, b'A', &h, 12).try_into().expect("iv"),
        seq: 0,
      };
      let _ = in_c.read_pkt(&mut rd, &mut stash).await;
      let mut acc = MockSshBuf::with_msg(6);
      acc.str("ssh-userauth");
      let _ = wr.write_all(out_c.seal(&acc.0)).await;
      let pk1 = in_c.read_pkt(&mut rd, &mut stash).await.expect("pk1");
      let mut pr = MockReader(&pk1[1..]);
      let _ = (pr.str(), pr.str(), pr.str(), pr.bool());
      let alg = pr.str().to_owned();
      let blob = pr.bytes().to_vec();
      assert_eq!(blob, expect_pub.to_bytes().expect("pub"));
      let mut okp = MockSshBuf::with_msg(60);
      okp.str(&alg);
      okp.bytes(&blob);
      let _ = wr.write_all(out_c.seal(&okp.0)).await;
      let _ = in_c.read_pkt(&mut rd, &mut stash).await;
      let _ = wr.write_all(out_c.seal(&[52])).await;
      let open = in_c.read_pkt(&mut rd, &mut stash).await.expect("open");
      let mut or = MockReader(&open[1..]);
      let _ = or.str();
      let cli_chan = or.u32();
      let mut conf = MockSshBuf::with_msg(91);
      conf.u32(cli_chan);
      conf.u32(1);
      conf.u32(1024 * 1024);
      conf.u32(32 * 1024);
      let _ = wr.write_all(out_c.seal(&conf.0)).await;
      let _exec = in_c.read_pkt(&mut rd, &mut stash).await.expect("exec");
      let mut succ = MockSshBuf::with_msg(99);
      succ.u32(cli_chan);
      let _ = wr.write_all(out_c.seal(&succ.0)).await;
      let mut pre = MockSshBuf::with_msg(94);
      pre.u32(cli_chan);
      pre.bytes(mpath_ssh::CTL_PRELUDE);
      let _ = wr.write_all(out_c.seal(&pre.0)).await;

      let (in_tx, in_rx) = mpsc::bounded_async::<StdResult<ControlMsg, CtlError>>(32);
      let (out_tx, out_rx) = mpsc::bounded_async::<Option<ControlMsg>>(32);
      let rx_t = spawn_local(async move {
        let mut buf = Vec::new();
        while let Some(pkt) = in_c.read_pkt(&mut rd, &mut stash).await {
          match pkt.first().copied() {
            Some(94) => {
              let mut dr = MockReader(&pkt[1..]);
              let _ = dr.u32();
              buf.extend_from_slice(dr.bytes());
              while buf.len() >= 4 {
                let flen = u32::from_be_bytes(buf[..4].try_into().expect("f")) as usize;
                if buf.len() < 4 + flen {
                  break;
                }
                let body: Vec<u8> = buf.drain(..4 + flen).skip(4).collect();
                let mut r = Reader::new(&body);
                if let Ok(m) = ControlMsg::decode(&mut r) {
                  let _ = in_tx.send(Ok(m)).await;
                }
              }
            }
            Some(96 | 97) => break,
            _ => {}
          }
        }
      });
      let ctl = ChannelCtl {
        ep: PeerEndpoint::ssh(b"e2e-ssh"),
        tx: out_tx,
        rx: in_rx,
      };
      let tx_t = spawn_local(async move {
        while let Ok(Some(msg)) = out_rx.recv().await {
          let mut body = vec![0u8; 4096];
          let mut w = Writer::new(&mut body[4..]);
          msg.encode(&mut w).expect("enc");
          let len = w.position();
          body[..4].copy_from_slice(&u32::try_from(len).unwrap_or(0).to_be_bytes());
          body.truncate(4 + len);
          let mut data_pkt = MockSshBuf::with_msg(94);
          data_pkt.u32(cli_chan);
          data_pkt.bytes(&body);
          let _ = wr.write_all(out_c.seal(&data_pkt.0)).await;
        }
      });

      let _ = serve_session_over_ctl(&ctl, Some(&sock_c), 1, 1).await;
      let _ = ctl.close().await;
      let _ = tx_t.await;
      let _ = rx_t.await;
      ssh_closed_c.set(true);
    })
    .detach();

    let key = ObfsKey::from_uuid([0x88u8; 16]);
    let target = SshTarget {
      host: "127.0.0.1".to_string(),
      hostname: "127.0.0.1".to_string(),
      port: ssh_port,
      user: "test".to_string(),
      identity_li: vec![cli_key_path],
      host_key_policy: HostKeyPolicy::Insecure,
      known_hosts_path: None,
      proxy_jump_li: Vec::new(),
      request_tty: RequestTty::Auto,
    };
    let opt = SshClientOpt {
      user: Some("test".to_string()),
      host: "127.0.0.1".to_string(),
      ssh_port: Some(ssh_port),
      identity_opt: None,
      host_key_policy: HostKeyPolicy::Insecure,
      auth_cfg: SshAuthConfig::default(),
      remote_bin: "bbb".to_string(),
      sock: Some(sock.clone()),
      daemon_idle_sec: 1,
      port_cnt: 1,
      tcp_only: false,
      timeout_sec: 30,
      predict: PredictMode::Adaptive,
      force_tty: false,
      disable_tty: false,
      cmd_li: Vec::new(),
    };
    let (boot, _srv_udp_li, _tcp_sa_li, ctl, _peer_ip) =
      boot_ssh_bbb_conn(&target, &opt, key, pty_sh_mode(80, 24)).await?;
    let conn = &boot.conn;
    // The client drops the bootstrap channel right after handoff; the session must not depend
    // on sshd staying alive.
    let _ = ctl.close().await;

    // SSH MUST close cleanly while bbb terminal session remains alive over multipath UDP!
    for _ in 0..20 {
      if ssh_closed.get() {
        break;
      }
      sleep(Duration::from_millis(20)).await;
    }
    assert!(
      ssh_closed.get(),
      "SSH bootstrap channel should close immediately"
    );

    let mut ssp = SspClient::new(80, 24);
    let alive_cmd = if cfg!(windows) {
      "Write-Output ('alive-after-' + 'ssh' + '-closed')\r"
    } else {
      "echo alive-after-$(echo ssh)-closed\n"
    };
    send_pty_line(conn, &mut ssp, alive_cmd).await?;
    wait_screen_contains(conn, &mut ssp, "alive-after-ssh-closed", pty_wait_dur()).await?;
    conn.close().await?;
    OK
  })
}

#[test]
fn e2e_7_cli_ssh_style_oneshot_exec_stdout_stderr_stdin_eof_and_exit() -> Result<()> {
  let bbb_bin = locate_bbb_bin()?;
  let tmp = TempDir::new("exec-cli")?;
  let sock = tmp.path().join("s");
  let (info, _daemon_h) = spawn_test_daemon(sock.clone(), 2)?;
  let srv_udp_sa = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), info.udp_port_li[0]);

  let rt = Runtime::new()?;

  // 7a. `bbb --direct <ADDR> --uuid <HEX> sh_cmd`: stdout + stderr separation + exact non-zero exit code 42.
  let uuid_a = [0xA1u8; 16];
  rt.block_on(ipc_create_session(
    &sock,
    uuid_a,
    SessionMode::Exec {
      cmd_li: vec![if cfg!(windows) {
        "[Console]::Out.Write('exec-out-line\n'); [Console]::Error.Write('exec-err-line\n'); exit 42".to_string()
      } else {
        "echo exec-out-line; echo exec-err-line >&2; exit 42".to_string()
      }],
    },
    30,
  ))?;
  let out_a = Command::new(&bbb_bin)
    .args([
      "--direct",
      &srv_udp_sa.to_string(),
      "--uuid",
      &encode_uuid_hex(&uuid_a),
      "ignored-cmd",
    ])
    .stdin(Stdio::null())
    .output()?;
  let out_stdout = String::from_utf8_lossy(&out_a.stdout);
  let out_stderr = String::from_utf8_lossy(&out_a.stderr);
  assert_eq!(
    out_a.status.code(),
    Some(42),
    "stdout={out_stdout:?} stderr={out_stderr:?}"
  );
  assert!(
    out_stdout.contains("exec-out-line"),
    "stdout={out_stdout:?}"
  );
  assert!(
    out_stderr.contains("exec-err-line"),
    "stderr={out_stderr:?}"
  );

  // 7b. Piped binary stdin + EOF (`cat`), exact byte passthrough.
  #[cfg(unix)]
  {
    let uuid_b = [0xB2u8; 16];
    rt.block_on(ipc_create_session(
      &sock,
      uuid_b,
      SessionMode::Exec {
        cmd_li: vec!["cat".to_string()],
      },
      30,
    ))?;
    let mut child = Command::new(&bbb_bin)
      .args([
        "--direct",
        &srv_udp_sa.to_string(),
        "--uuid",
        &encode_uuid_hex(&uuid_b),
        "cat",
      ])
      .stdin(Stdio::piped())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .spawn()?;
    let payload = b"\x00\x01bbb-binary-pipe\xff\n";
    child.stdin.take().expect("stdin").write_all(payload)?;
    let out_b = child.wait_with_output()?;
    assert!(out_b.status.success());
    assert_eq!(out_b.stdout, payload);
  }
  OK
}

#[test]
fn e2e_8_tty_mode_roam_countdown_and_preexited_sessions() -> Result<()> {
  // 8a. RequestTty + resolve_session_mode interactive vs piped matrix.
  // Auto follows OpenSSH: a remote command runs over the plain pipe unless `-t` is given.
  assert!(matches!(
    resolve_session_mode(
      false,
      false,
      RequestTty::Auto,
      true,
      true,
      (80, 24),
      vec!["/home/winix/.tmux_default".into()],
    ),
    SessionMode::Exec { .. }
  ));
  assert!(matches!(
    resolve_session_mode(
      false,
      false,
      RequestTty::Auto,
      true,
      true,
      (80, 24),
      Vec::new()
    ),
    SessionMode::Pty { .. }
  ));
  assert!(matches!(
    resolve_session_mode(
      false,
      false,
      RequestTty::Auto,
      true,
      false,
      (80, 24),
      vec!["ls".into()],
    ),
    SessionMode::Exec { .. }
  ));
  assert!(matches!(
    resolve_session_mode(
      false,
      false,
      RequestTty::Yes,
      true,
      false,
      (80, 24),
      vec!["ls".into()],
    ),
    SessionMode::Pty { .. }
  ));
  assert!(matches!(
    resolve_session_mode(
      false,
      false,
      RequestTty::No,
      true,
      true,
      (80, 24),
      Vec::new()
    ),
    SessionMode::Exec { .. }
  ));
  assert!(matches!(
    resolve_session_mode(
      true,
      false,
      RequestTty::No,
      false,
      false,
      (80, 24),
      vec!["cmd".into()],
    ),
    SessionMode::Pty { .. }
  ));

  // 8b. Reconnect backoff schedule & localized countdown formatting.
  assert_eq!(reconnect_backoff_sec(0), 2);
  assert_eq!(reconnect_backoff_sec(1), 3);
  assert_eq!(reconnect_backoff_sec(2), 5);
  assert_eq!(reconnect_backoff_sec(3), 8);
  assert_eq!(reconnect_backoff_sec(4), 10);
  assert_eq!(reconnect_backoff_sec(9), 10);

  let now = Instant::now();
  let waiting = reconnect_banner_text(
    Duration::from_secs(3),
    1,
    Some(now + Duration::from_millis(1200)),
    false,
    now,
  );
  assert!(waiting.contains("失联 3s"), "waiting={waiting}");
  assert!(waiting.contains("2s 后自动重连"), "waiting={waiting}");
  assert!(waiting.contains("第 2 次"), "waiting={waiting}");

  let active = reconnect_banner_text(Duration::from_secs(5), 2, None, true, now);
  assert!(active.contains("正在重连 (第 2 次)"), "active={active}");

  // 8c. Pre-exited fast Exec and PTY sessions survive delayed client connection.
  let tmp = TempDir::new("preexit")?;
  let sock = tmp.path().join("s");
  let (info, _daemon_h) = spawn_test_daemon(sock.clone(), 2)?;
  let srv_udp_sa = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), info.udp_port_li[0]);

  Runtime::new()?.block_on(async move {
    let uuid_exec = [0xC1u8; 16];
    ipc_create_session(
      &sock,
      uuid_exec,
      SessionMode::Exec {
        cmd_li: vec!["echo preexit-exec-ok; exit 7".to_string()],
      },
      30,
    )
    .await?;
    // Simulate WAN punch delay so child exits BEFORE client UDP connect begins.
    sleep(Duration::from_millis(350)).await;
    let conn = connect_direct_test_conn(srv_udp_sa, ObfsKey::from_uuid(uuid_exec)).await?;
    let mut decoder = ExecFrameDecoder::default();
    let mut out_buf = Vec::new();
    let mut got_code = None;
    while let Some(chunk) = conn.recv().await {
      decoder.push(&chunk.data);
      while let Some(frame) = decoder.next_frame()? {
        match frame {
          ExecStreamFrame::Stdout(b) => out_buf.extend_from_slice(&b),
          ExecStreamFrame::Exit(code) => {
            got_code = Some(code);
            break;
          }
          _ => {}
        }
      }
      if got_code.is_some() {
        break;
      }
    }
    assert_eq!(got_code, Some(7));
    assert!(String::from_utf8_lossy(&out_buf).contains("preexit-exec-ok"));
    conn.close().await?;

    #[cfg(unix)]
    {
      let uuid_pty = [0xC2u8; 16];
      ipc_create_session(
        &sock,
        uuid_pty,
        SessionMode::Pty {
          col_cnt: 80,
          row_cnt: 24,
          cmd_li: vec!["echo preexit-pty-ok; exit 9".to_string()],
        },
        30,
      )
      .await?;
      sleep(Duration::from_millis(750)).await;
      let pconn = connect_direct_test_conn(srv_udp_sa, ObfsKey::from_uuid(uuid_pty)).await?;
      let mut ssp = SspClient::new(80, 24);
      let mut pty_exit = None;
      let deadline = Instant::now() + Duration::from_secs(5);
      while Instant::now() < deadline {
        if let Some(hb) = ssp.build_user_msg(true, Instant::now()) {
          let _ = pconn.try_send_datagram(hb);
        }
        if let Ok(Some(frag)) = timeout(Duration::from_millis(100), pconn.recv_datagram()).await
          && let Ok(Some(up)) = ssp.on_wire_fragment(&frag)
          && let Some(code) = up.exit_code
        {
          pty_exit = Some(code);
          break;
        }
      }
      assert_eq!(pty_exit, Some(9));
      assert!(screen_text(ssp.screen()).contains("preexit-pty-ok"));
      pconn.close().await?;
    }
    OK
  })
}
