//! Daemon lifecycle: private socket directory, concurrent sessions, keepalive
//! and idle auto-exit.

#![expect(
  clippy::disallowed_methods,
  reason = "test harness waits for daemon startup"
)]

use std::{
  fs,
  net::{IpAddr, Ipv4Addr, SocketAddr},
  thread,
  time::{Duration, Instant},
};

use aok::{OK, Result, anyhow};
use bbb::{
  client::connect_direct_test_conn,
  daemon::{DaemonCfg, run_daemon},
  ipc::{SessionMode, prepare_sock_dir, stop_daemon},
  proto::{ExecFrameDecoder, ExecStreamFrame},
};
use bbb_term::SspClient;
use hio::{
  Runtime,
  time::{sleep, timeout},
};
use mpath_obfs::ObfsKey;

use crate::common::{
  TempDir, ipc_create_session, pty_sh_mode, pty_wait_dur, send_pty_line, spawn_test_daemon,
  wait_screen_contains,
};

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
