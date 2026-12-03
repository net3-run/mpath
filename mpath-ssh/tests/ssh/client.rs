use std::{
  net::SocketAddr,
  time::{Duration, Instant},
};

use aok::{OK, Void};
use hio::{Runtime, net::current_net_core, tcp::TcpListener, time::sleep};
use mpath_ssh::{Error, SshAuthConfig, SshClient};

use crate::common::insecure_target;

#[test]
fn auth_debug_redacts_secret_material() {
  let auth = SshAuthConfig {
    password: Some("pw-super-secret".into()),
    passphrase: Some("pp-super-secret".into()),
    inline_key_li: vec!["-----BEGIN OPENSSH PRIVATE KEY-----\nkey-body\n".into()],
    handshake_timeout: Some(Duration::from_secs(7)),
    rekey_byte_limit: Some(4096),
    rekey_time_limit: Some(Duration::from_secs(3600)),
  };
  let shown = format!("{auth:?}");
  for secret in ["pw-super-secret", "pp-super-secret", "key-body"] {
    assert!(!shown.contains(secret), "leaked {secret} in {shown}");
  }
  assert!(shown.contains("SshAuthConfig"));
  assert!(shown.contains("<redacted>"));
  assert!(shown.contains("Some(4096)"));
}

#[test]
fn handshake_timeout_returns_timeout_error() -> Void {
  let rt = Runtime::new()?;
  rt.block_on(async {
    let core = current_net_core();
    let listener = TcpListener::bind(core, SocketAddr::from(([127, 0, 0, 1], 0)))?;
    let addr = listener.local_addr()?;
    let srv_task = rt.spawn(async move {
      let (_stream, _) = listener.accept().await.expect("accept");
      sleep(Duration::from_millis(600)).await;
    });
    let target = insecure_target(addr.port());
    let mut auth = SshAuthConfig::default();
    auth.handshake_timeout = Some(Duration::from_millis(120));
    let started = Instant::now();
    let err = match SshClient::connect(&target, &auth).await {
      Ok(_) => panic!("stalled handshake must time out"),
      Err(e) => e,
    };
    assert!(
      matches!(err, Error::Timeout),
      "expected Timeout, got {err:?}"
    );
    assert!(started.elapsed() < Duration::from_secs(1));
    let _ = srv_task.await;
    OK
  })
}
