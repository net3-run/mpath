//! Embedded SSH bootstrap: a minimal mock sshd proves the PTY session survives
//! the SSH control channel closing.

use std::{
  cell::Cell,
  fs,
  net::{IpAddr, Ipv4Addr, SocketAddr},
  rc::Rc,
  time::Duration,
};

use aok::{OK, Result};
use bbb::{
  client::{SshClientOpt, boot_ssh_bbb_conn},
  serve_session::serve_session_over_ctl,
};
use bbb_term::{PredictMode, SspClient};
use hio::{Runtime, net::current_net_core, spawn_local, tcp::TcpListener, time::sleep};
use mpath_ctl::{ControlChannel, PeerEndpoint};
use mpath_obfs::ObfsKey;
use mpath_ssh::{
  CipherKind, HostKeyPolicy, RequestTty, SshAuthConfig, SshTarget,
  test_util::{MockIdentity, MockSshServer},
};

use crate::common::{
  TempDir, pty_sh_mode, pty_wait_dur, send_pty_line, spawn_test_daemon, wait_screen_contains,
};

#[test]
fn e2e_6_embedded_ssh_bootstrap_closes_ssh_and_pty_continues() -> Result<()> {
  let tmp = TempDir::new("ssh-e2e")?;
  let sock = tmp.path().join("s");
  let (_info, _daemon_h) = spawn_test_daemon(sock.clone(), 1)?;

  let cli_key = MockIdentity::new(3)?;
  let srv_key = MockIdentity::new(4)?;
  let cli_key_path = tmp.path().join("id_ed25519");
  fs::write(&cli_key_path, cli_key.pem())?;
  let expect_pub = cli_key.public_key();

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
      let srv = MockSshServer::new(srv_key.key().clone())
        .client_key(expect_pub)
        .cipher(CipherKind::Aes256Gcm)
        .banner("SSH-2.0-bbb_e2e_1.0");
      let Ok(mut sess) = srv.accept(stream).await else {
        return;
      };
      let Ok(open) = sess.accept_channel_open().await else {
        return;
      };
      let cli_chan = open.local_id;
      if sess.accept_exec(cli_chan).await.is_err() || sess.send_prelude(cli_chan).await.is_err() {
        return;
      }
      let ctl = sess.into_ctl_channel(cli_chan, PeerEndpoint::ssh(b"e2e-ssh"));
      let _ = serve_session_over_ctl(&ctl, Some(&sock_c), 1, 1).await;
      let _ = ctl.close().await;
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
