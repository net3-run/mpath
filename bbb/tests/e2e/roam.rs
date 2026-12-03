//! Roaming, transport fallback, lossy links and reconnect banner behaviour.

use std::{
  cell::Cell,
  net::{IpAddr, Ipv4Addr, SocketAddr},
  rc::Rc,
  time::{Duration, Instant},
};

use aok::{OK, Result, anyhow};
use bbb::{
  cli::resolve_session_mode,
  client::{
    connect_direct_test_conn, reconnect_backoff_sec, reconnect_banner_text, roam_client_new_udp,
  },
  ipc::SessionMode,
  proto::{ExecFrameDecoder, ExecStreamFrame},
  pty::{PtyEvent, PtyReactor, PtySpec},
};
use bbb_term::{PredictMode, PredictionEngine, SspClient, SspHost, UserAction, UserMsg, attr};
use hio::{
  Either, Runtime, select, spawn_local,
  sync::AbortSource,
  time::{sleep, timeout},
};
use mpath_codec::{Decode, Reader};
use mpath_core::MpConfig;
use mpath_hio::{HioMpMux, HioUdpLink, LocalSlabPool};
use mpath_link::{AsyncLink, LinkAddr};
use mpath_obfs::ObfsKey;
use mpath_ssh::RequestTty;

use crate::common::{
  TempDir, connect_tcp_loopback, ipc_create_session, pty_sh_mode, pty_wait_dur, screen_text,
  send_pty_line, spawn_test_daemon, wait_screen_contains,
};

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
    let conn = connect_tcp_loopback(srv_tcp_sa.port(), key).await?;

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
    let srv_udp = HioUdpLink::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))?;
    let srv_addr = *srv_udp.local();
    let srv_sa = srv_addr.to_socket_addr().map_err(|_| anyhow!("bad sa"))?;

    let proxy_sock = HioUdpLink::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0))?;
    let proxy_sa = proxy_sock
      .local()
      .to_socket_addr()
      .map_err(|_| anyhow!("bad proxy sa"))?;

    let key = ObfsKey::from_uuid([0x77u8; 16]);
    let mux = HioMpMux::new(vec![srv_udp], Vec::new())?;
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
          drop(res_pair.1);
          break;
        };
        page.truncate(n);
        let Ok(src_sa) = src.to_socket_addr() else {
          continue;
        };
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        // Inject 15% packet loss on non-handshake packets; keep initial handshake reliable to measure SSP recovery cleanly.
        let drop_pkt = (rng % 100) < 15 && cli_sa_c.get().is_some();
        if drop_pkt {
          continue;
        }
        let target = if src_sa == srv_sa {
          let Some(csa) = cli_sa_c.get() else {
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
