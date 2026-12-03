//! CLI surface: one-shot exec over `--direct`, and the local daemon session
//! registry (`--ls` / `--attach` / `--kill`).

#[cfg(unix)]
use std::io::Write;
use std::{
  net::{IpAddr, Ipv4Addr, SocketAddr},
  path::Path,
  process::{Command, Stdio},
  time::{Duration, Instant},
};

use aok::{OK, Result, anyhow};
use bbb::{
  cli::encode_uuid_hex,
  client::connect_direct_test_conn,
  ipc::{IpcReq, IpcResp, SessionInfo, SessionMode, recv_ipc, send_ipc},
};
use bbb_term::SspClient;
use hio::{Runtime, net::current_net_core, time::sleep, uds::UnixStream};
use mpath_obfs::ObfsKey;

use crate::common::{
  TempDir, connect_tcp_loopback, ipc_create_session, locate_bbb_bin, pty_sh_mode, pty_wait_dur,
  send_pty_line, spawn_test_daemon, wait_screen_contains,
};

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

async fn ipc_list_session(sock_path: &Path) -> Result<Vec<SessionInfo>> {
  let mut stream = UnixStream::connect(current_net_core(), sock_path).await?;
  send_ipc(&mut stream, &IpcReq::ListSession).await?;
  match recv_ipc::<IpcResp>(&mut stream).await? {
    IpcResp::SessionList { session_li } => Ok(session_li),
    other => Err(anyhow!("unexpected ipc list response: {other:?}")),
  }
}

async fn ipc_attach_session(sock_path: &Path, uuid: [u8; 16]) -> Result<([u8; 16], u16)> {
  let mut stream = UnixStream::connect(current_net_core(), sock_path).await?;
  send_ipc(
    &mut stream,
    &IpcReq::AttachSession {
      uuid,
      peer_visible_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
      client_prof_byte_li: Vec::new(),
    },
  )
  .await?;
  match recv_ipc::<IpcResp>(&mut stream).await? {
    IpcResp::SessionAttached {
      ok: true,
      transport_uuid,
      tcp_v4_port,
      ..
    } => Ok((transport_uuid, tcp_v4_port)),
    IpcResp::SessionAttached { err_msg, .. } => Err(anyhow!("attach failed: {err_msg}")),
    other => Err(anyhow!("unexpected ipc attach response: {other:?}")),
  }
}

async fn ipc_kill_session(sock_path: &Path, uuid: [u8; 16]) -> Result<bool> {
  let mut stream = UnixStream::connect(current_net_core(), sock_path).await?;
  send_ipc(&mut stream, &IpcReq::KillSession { uuid }).await?;
  match recv_ipc::<IpcResp>(&mut stream).await? {
    IpcResp::SessionKilled { ok, .. } => Ok(ok),
    other => Err(anyhow!("unexpected ipc kill response: {other:?}")),
  }
}

#[test]
fn e2e_9_multi_session_list_detach_reattach_and_kill() -> Result<()> {
  let tmp = TempDir::new("reattach")?;
  let sock = tmp.path().join("s");
  let (info, _daemon_h) = spawn_test_daemon(sock.clone(), 2)?;
  let srv_udp_sa = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), info.udp_port_li[0]);

  Runtime::new()?.block_on(async move {
    let uuid_a = [0xD1u8; 16];
    let uuid_b = [0xD2u8; 16];

    ipc_create_session(&sock, uuid_a, pty_sh_mode(80, 24), 30).await?;
    ipc_create_session(&sock, uuid_b, pty_sh_mode(80, 24), 30).await?;

    let c_a = connect_direct_test_conn(srv_udp_sa, ObfsKey::from_uuid(uuid_a)).await?;
    let c_b = connect_direct_test_conn(srv_udp_sa, ObfsKey::from_uuid(uuid_b)).await?;
    let mut ssp_a = SspClient::new(80, 24);
    let mut ssp_b = SspClient::new(80, 24);

    let mark_cmd_a = if cfg!(windows) {
      "Write-Output ('MARK_A_' + 'KEEP')\r"
    } else {
      "echo MARK_A_$(echo KEEP)\n"
    };
    let mark_cmd_b = if cfg!(windows) {
      "Write-Output ('MARK_B_' + 'KEEP')\r"
    } else {
      "echo MARK_B_$(echo KEEP)\n"
    };
    send_pty_line(&c_a, &mut ssp_a, mark_cmd_a).await?;
    send_pty_line(&c_b, &mut ssp_b, mark_cmd_b).await?;
    wait_screen_contains(&c_a, &mut ssp_a, "MARK_A_KEEP", pty_wait_dur()).await?;
    wait_screen_contains(&c_b, &mut ssp_b, "MARK_B_KEEP", pty_wait_dur()).await?;

    let list_1 = ipc_list_session(&sock).await?;
    assert_eq!(list_1.len(), 2, "expected 2 live sessions: {list_1:?}");
    assert!(list_1.iter().any(|s| s.uuid == uuid_a && s.mode_tag == 1));
    assert!(list_1.iter().any(|s| s.uuid == uuid_b && s.mode_tag == 1));

    // Client A disconnects/detaches; session A must survive inside daemon.
    let _ = c_a.close().await;
    sleep(Duration::from_millis(80)).await;

    let (transport_uuid, tcp_port) = ipc_attach_session(&sock, uuid_a).await?;
    assert_ne!(tcp_port, 0);
    let c_a2 = connect_tcp_loopback(tcp_port, ObfsKey::from_uuid(transport_uuid)).await?;
    let mut ssp_a2 = SspClient::new(80, 24);
    // Notify server so `force_full_sync()` flushes the live screen cells from frame 0.
    if let Some(hb) = ssp_a2.build_user_msg(true, Instant::now()) {
      c_a2.send_datagram(hb).await?;
    }
    wait_screen_contains(&c_a2, &mut ssp_a2, "MARK_A_KEEP", pty_wait_dur()).await?;

    let after_cmd = if cfg!(windows) {
      "Write-Output ('REATTACH_' + 'OK')\r"
    } else {
      "echo REATTACH_$(echo OK)\n"
    };
    send_pty_line(&c_a2, &mut ssp_a2, after_cmd).await?;
    wait_screen_contains(&c_a2, &mut ssp_a2, "REATTACH_OK", pty_wait_dur()).await?;

    // Kill only session A; session B must remain listed and fully functional.
    assert!(ipc_kill_session(&sock, uuid_a).await?);
    let mut gone = false;
    for _ in 0..20 {
      let li = ipc_list_session(&sock).await?;
      if li.len() == 1 && li[0].uuid == uuid_b {
        gone = true;
        break;
      }
      sleep(Duration::from_millis(25)).await;
    }
    assert!(gone, "killed session A must be removed from ListSession");

    let alive_cmd_b = if cfg!(windows) {
      "Write-Output ('STILL_' + 'ALIVE_B')\r"
    } else {
      "echo STILL_$(echo ALIVE_B)\n"
    };
    send_pty_line(&c_b, &mut ssp_b, alive_cmd_b).await?;
    wait_screen_contains(&c_b, &mut ssp_b, "STILL_ALIVE_B", pty_wait_dur()).await?;

    let _ = (c_a2.close().await, c_b.close().await);
    OK
  })
}
