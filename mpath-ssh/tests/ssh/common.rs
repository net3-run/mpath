use std::{
  env,
  path::PathBuf,
  process,
  time::{SystemTime, UNIX_EPOCH},
};

use mpath_ssh::{HostKeyPolicy, RequestTty, SshTarget};
use ssh_key::{LineEnding, PrivateKey, private::Ed25519Keypair};

pub const USER: &str = "tester";

pub fn temp_path(tag: &str) -> PathBuf {
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_nanos());
  env::temp_dir().join(format!("mpath-ssh-{tag}-{}-{nanos}", process::id()))
}

pub fn test_key(seed: u8) -> PrivateKey {
  PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
}

pub fn key_pem(key: &PrivateKey) -> aok::Result<String> {
  Ok(key.to_openssh(LineEnding::LF)?.to_string())
}

pub fn target(port: u16, policy: HostKeyPolicy) -> SshTarget {
  SshTarget {
    host: "127.0.0.1".into(),
    hostname: "127.0.0.1".into(),
    port,
    user: USER.into(),
    identity_li: Vec::new(),
    host_key_policy: policy,
    known_hosts_path: None,
    proxy_jump_li: Vec::new(),
    request_tty: RequestTty::Auto,
  }
}

pub fn insecure_target(port: u16) -> SshTarget {
  target(port, HostKeyPolicy::Insecure)
}
