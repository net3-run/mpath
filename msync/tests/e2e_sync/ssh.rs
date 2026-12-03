//! SSH control-plane bootstrap against the shared `mpath-ssh` mock server.

use std::{fs, path::PathBuf, sync::mpsc::channel, thread, time::Duration};

use aok::{OK, Void, anyhow};
use hio::{
  Runtime,
  net::current_net_core,
  tcp::{TcpListener, TcpStream},
};
use mpath_ctl::{ControlChannel, PeerEndpoint};
use mpath_ssh::{
  CipherKind, HostKeyPolicy, RequestTty, SshAuthConfig, SshTarget,
  test_util::{MockIdentity, MockSshServer},
};
use msync::{
  SyncConfig, bootstrap_server_over_ctl,
  runner::ssh::{SshSyncJob, run_ssh_sync_with_target},
};

use crate::common::{TempDir, default_common, make_varied_payload};

async fn run_mock_ssh_msync_session(
  stream: TcpStream,
  srv: MockSshServer,
  srv_root: PathBuf,
) -> Void {
  let mut sess = srv.accept(stream).await?;
  let open = sess.accept_channel_open().await?;
  let cli_chan = open.local_id;
  let exec_cmd = sess.accept_exec(cli_chan).await?;
  if exec_cmd.contains("missing-msync-bin") {
    return sess
      .send_missing_cmd(cli_chan, b"sh: missing-msync-bin: command not found\n")
      .await
      .map_err(Into::into);
  }
  sess.send_prelude(cli_chan).await?;
  let srv_ctl = sess.into_ctl_channel(cli_chan, PeerEndpoint::ssh(b"ssh-mock-client"));
  let mut srv_cfg = SyncConfig::new(srv_root);
  srv_cfg.pin_cpu = false;
  let _ = bootstrap_server_over_ctl(&srv_ctl, srv_cfg).await;
  let _ = srv_ctl.close().await;
  OK
}

#[test]
fn ssh_control_plane_e2e_sync_and_missing_bin_hint() -> Void {
  let host_key = MockIdentity::new(11)?;
  let client_key = MockIdentity::new(22)?;
  let client_pem = client_key.pem().to_owned();

  for (case_idx, (push, tcp_only, bin_name)) in [
    (true, false, "msync"),
    (false, true, "msync"),
    (true, false, "missing-msync-bin"),
  ]
  .into_iter()
  .enumerate()
  {
    let local_dir = TempDir::new("ssh-local")?;
    let remote_dir = TempDir::new("ssh-remote")?;
    let sample = make_varied_payload(64 * 1024, (case_idx + 1) as u64);
    if push {
      fs::write(local_dir.path().join("sync.bin"), &sample)?;
    } else {
      fs::write(remote_dir.path().join("sync.bin"), &sample)?;
    }

    let (port_tx, port_rx) = channel();
    let srv = MockSshServer::new(host_key.key().clone())
      .client_key(client_key.public_key())
      .cipher(CipherKind::Aes256Gcm)
      .banner("SSH-2.0-mock_msync_ssh_1.0");
    let r_dir = remote_dir.path().to_path_buf();
    let srv_thread = thread::spawn(move || -> Void {
      Runtime::new()?.block_on(async move {
        let listener = TcpListener::bind(current_net_core(), "127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let _ = port_tx.send(port);
        let (stream, _) = listener.accept().await?;
        run_mock_ssh_msync_session(stream, srv, r_dir).await
      })
    });

    let ssh_port = port_rx
      .recv_timeout(Duration::from_secs(10))
      .map_err(|err| anyhow!("mock ssh listen timeout: {err}"))?;
    let target = SshTarget {
      host: "127.0.0.1".into(),
      hostname: "127.0.0.1".into(),
      port: ssh_port,
      user: "tester".into(),
      identity_li: Vec::new(),
      host_key_policy: HostKeyPolicy::Insecure,
      known_hosts_path: None,
      proxy_jump_li: Vec::new(),
      request_tty: RequestTty::Auto,
    };
    let mut auth = SshAuthConfig::default();
    auth.inline_key_li = vec![client_pem.clone()];

    let res = run_ssh_sync_with_target(
      &target,
      &auth,
      SshSyncJob {
        local_path: local_dir.path().to_path_buf(),
        remote_path: remote_dir.path().to_string_lossy().into_owned(),
        push,
        remote_bin: bin_name.to_owned(),
        tcp_only,
        common: default_common(),
      },
    );

    if bin_name == "missing-msync-bin" {
      let err = res.expect_err("missing remote binary must fail");
      assert_eq!(err.exit_code(), 127);
      let msg = err.to_string();
      assert!(msg.contains("missing-msync-bin"));
      assert!(msg.contains("--remote-bin"));
    } else {
      let stat = res?;
      assert_eq!(stat.total_files, 1);
      if push {
        assert_eq!(fs::read(remote_dir.path().join("sync.bin"))?, sample);
      } else {
        assert_eq!(fs::read(local_dir.path().join("sync.bin"))?, sample);
      }
    }

    srv_thread
      .join()
      .map_err(|_| anyhow!("mock ssh server panicked"))??;
  }
  OK
}
