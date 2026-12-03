use std::{fmt, fs, path::Path, time::Duration};

use hio::spawn_blocking;
use signature::Signer;
use ssh_encoding::Encode;
use ssh_key::{Algorithm, EcdsaCurve, PrivateKey, PublicKey, Signature};
use zeroize::{Zeroize, Zeroizing};

use crate::{
  Error, Result, agent,
  config::SshTarget,
  transport::SshTransport,
  wire::{SshBuf, SshReader},
};

/// Default timeout covering TCP dial, KEX, host verification, userauth, and channel setup.
pub const DEFAULT_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
/// Default encrypted byte threshold triggering an RFC 4253 session rekey (1 GiB).
pub const DEFAULT_REKEY_BYTE: u64 = 1 << 30;
/// Default elapsed-time threshold triggering an RFC 4253 session rekey (1 hour).
pub(crate) const DEFAULT_REKEY_TIME: Duration = Duration::from_secs(60 * 60);
pub(crate) const DEFAULT_REKEY_PKT: u32 = 1 << 30;

const SSH_MSG_SERVICE_REQUEST: u8 = 5;
const SSH_MSG_SERVICE_ACCEPT: u8 = 6;
const SSH_MSG_USERAUTH_REQUEST: u8 = 50;
const SSH_MSG_USERAUTH_FAILURE: u8 = 51;
const SSH_MSG_USERAUTH_SUCCESS: u8 = 52;
const SSH_MSG_USERAUTH_BANNER: u8 = 53;
const SSH_MSG_USERAUTH_PK_OK: u8 = 60;

/// Authentication credentials supplementing `~/.ssh/config` and `ssh-agent`.
#[derive(Clone, Default)]
pub struct SshAuthConfig {
  pub password: Option<String>,
  pub passphrase: Option<String>,
  pub inline_key_li: Vec<String>,
  pub handshake_timeout: Option<Duration>,
  pub rekey_byte_limit: Option<u64>,
  pub rekey_time_limit: Option<Duration>,
}

impl fmt::Debug for SshAuthConfig {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let secret = |value: &Option<String>| value.as_ref().map(|_| "<redacted>");
    f.debug_struct("SshAuthConfig")
      .field("password", &secret(&self.password))
      .field("passphrase", &secret(&self.passphrase))
      .field(
        "inline_key_li",
        &format_args!("{} <redacted>", self.inline_key_li.len()),
      )
      .field("handshake_timeout", &self.handshake_timeout)
      .field("rekey_byte_limit", &self.rekey_byte_limit)
      .field("rekey_time_limit", &self.rekey_time_limit)
      .finish()
  }
}

impl SshAuthConfig {
  #[must_use]
  pub(crate) fn effective_timeout(&self) -> Duration {
    self.handshake_timeout.unwrap_or(DEFAULT_HANDSHAKE_TIMEOUT)
  }

  #[must_use]
  pub(crate) fn effective_rekey_byte_limit(&self) -> u64 {
    self.rekey_byte_limit.unwrap_or(DEFAULT_REKEY_BYTE).max(1)
  }

  #[must_use]
  pub(crate) fn effective_rekey_time_limit(&self) -> Duration {
    self
      .rekey_time_limit
      .unwrap_or(DEFAULT_REKEY_TIME)
      .max(Duration::from_millis(1))
  }
}

impl Drop for SshAuthConfig {
  fn drop(&mut self) {
    if let Some(p) = &mut self.password {
      p.zeroize();
    }
    if let Some(p) = &mut self.passphrase {
      p.zeroize();
    }
    for k in &mut self.inline_key_li {
      k.zeroize();
    }
  }
}

/// Runs RFC 4252 user authentication (`ssh-agent`, configured/inline keys, password fallback).
pub(crate) async fn authenticate(
  transport: &mut SshTransport,
  target: &SshTarget,
  auth: &SshAuthConfig,
) -> Result<()> {
  let mut req = SshBuf::with_msg(SSH_MSG_SERVICE_REQUEST);
  req.str("ssh-userauth");
  transport.send_packet(req.as_slice()).await?;

  let accept = transport.recv_packet().await?;
  if accept.first().copied() != Some(SSH_MSG_SERVICE_ACCEPT) {
    return Err(Error::Protocol("expected SSH_MSG_SERVICE_ACCEPT".into()));
  }

  // 1. Try OpenSSH agent keys first when available.
  for id in agent::list_identity().await {
    let alg = agent_auth_alg(&id.key_type);
    if try_agent_key(transport, &target.user, &id.blob, alg).await? {
      return Ok(());
    }
  }

  // 2. Try inline private keys (useful for tests/embedded callers).
  for pem in &auth.inline_key_li {
    if let Ok(key) = load_openssh_pem_async(pem, auth.passphrase.as_deref()).await
      && try_private_key(transport, &target.user, &key).await?
    {
      return Ok(());
    }
  }

  // 3. Try configured/default OpenSSH key files on disk off the reactor core.
  for path in &target.identity_li {
    if let Ok(key) = load_key_file_async(path, auth.passphrase.as_deref()).await
      && try_private_key(transport, &target.user, &key).await?
    {
      return Ok(());
    }
  }

  // 4. Optional password fallback.
  if let Some(password) = auth.password.as_deref()
    && try_password(transport, &target.user, password).await?
  {
    return Ok(());
  }

  Err(Error::AuthFailed)
}

fn agent_auth_alg(key_type: &str) -> &str {
  if key_type == "ssh-rsa" {
    "rsa-sha2-512"
  } else {
    key_type
  }
}

fn publickey_auth_alg(key: &PublicKey) -> Result<&'static str> {
  match key.algorithm() {
    Algorithm::Ed25519 => Ok("ssh-ed25519"),
    Algorithm::Ecdsa { curve } => match curve {
      EcdsaCurve::NistP256 => Ok("ecdsa-sha2-nistp256"),
      EcdsaCurve::NistP384 => Ok("ecdsa-sha2-nistp384"),
      EcdsaCurve::NistP521 => Ok("ecdsa-sha2-nistp521"),
    },
    Algorithm::Rsa { .. } => Ok("rsa-sha2-512"),
    other => Err(Error::Protocol(format!(
      "unsupported ssh userauth key algorithm: {other}"
    ))),
  }
}

async fn load_openssh_pem_async(pem: &str, passphrase: Option<&str>) -> Result<PrivateKey> {
  let pem_owned = Zeroizing::new(pem.to_owned());
  let pass_owned = passphrase.map(|s| Zeroizing::new(s.to_owned()));
  spawn_blocking(move || load_openssh_pem(&pem_owned, pass_owned.as_deref().map(String::as_str)))
    .await?
}

async fn load_key_file_async(path: &Path, passphrase: Option<&str>) -> Result<PrivateKey> {
  let path_owned = path.to_path_buf();
  let pass_owned = passphrase.map(|s| Zeroizing::new(s.to_owned()));
  spawn_blocking(move || load_key_file(&path_owned, pass_owned.as_deref().map(String::as_str)))
    .await?
}

fn load_openssh_pem(pem: &str, passphrase: Option<&str>) -> Result<PrivateKey> {
  let key = PrivateKey::from_openssh(pem)?;
  if key.is_encrypted() {
    let pass = passphrase.ok_or(Error::AuthFailed)?;
    Ok(key.decrypt(pass)?)
  } else {
    Ok(key)
  }
}

fn load_key_file(path: &Path, passphrase: Option<&str>) -> Result<PrivateKey> {
  let pem = Zeroizing::new(fs::read_to_string(path)?);
  load_openssh_pem(&pem, passphrase)
}

fn build_pk_payload(session_id: &[u8], user: &str, alg: &str, key_blob: &[u8]) -> Vec<u8> {
  let mut buf = SshBuf::new();
  buf.bytes(session_id);
  buf.u8(SSH_MSG_USERAUTH_REQUEST);
  buf.str(user);
  buf.str("ssh-connection");
  buf.str("publickey");
  buf.bool(true);
  buf.str(alg);
  buf.bytes(key_blob);
  buf.into_vec()
}

async fn recv_auth_reply(transport: &mut SshTransport) -> Result<Vec<u8>> {
  loop {
    let pkt = transport.recv_packet().await?;
    if pkt.first().copied() == Some(SSH_MSG_USERAUTH_BANNER) {
      continue;
    }
    return Ok(pkt);
  }
}

async fn probe_publickey(
  transport: &mut SshTransport,
  user: &str,
  alg: &str,
  key_blob: &[u8],
) -> Result<Option<bool>> {
  let mut req = SshBuf::with_msg(SSH_MSG_USERAUTH_REQUEST);
  req.str(user);
  req.str("ssh-connection");
  req.str("publickey");
  req.bool(false);
  req.str(alg);
  req.bytes(key_blob);
  transport.send_packet(req.as_slice()).await?;

  let reply = recv_auth_reply(transport).await?;
  match reply.first().copied() {
    Some(SSH_MSG_USERAUTH_SUCCESS) => Ok(Some(true)),
    Some(SSH_MSG_USERAUTH_PK_OK) => Ok(None),
    Some(SSH_MSG_USERAUTH_FAILURE) => {
      let mut r = SshReader::new(&reply[1..]);
      r.skip_str()?;
      Ok(Some(false))
    }
    other => Err(Error::Protocol(format!(
      "unexpected ssh userauth reply: {other:?}"
    ))),
  }
}

async fn send_signed_publickey(
  transport: &mut SshTransport,
  user: &str,
  alg: &str,
  key_blob: &[u8],
  sig_blob: &[u8],
) -> Result<bool> {
  let mut req = SshBuf::with_msg(SSH_MSG_USERAUTH_REQUEST);
  req.str(user);
  req.str("ssh-connection");
  req.str("publickey");
  req.bool(true);
  req.str(alg);
  req.bytes(key_blob);
  req.bytes(sig_blob);
  transport.send_packet(req.as_slice()).await?;

  let reply = recv_auth_reply(transport).await?;
  match reply.first().copied() {
    Some(SSH_MSG_USERAUTH_SUCCESS) => Ok(true),
    Some(SSH_MSG_USERAUTH_FAILURE) => Ok(false),
    other => Err(Error::Protocol(format!(
      "unexpected ssh signature reply: {other:?}"
    ))),
  }
}

async fn try_agent_key(
  transport: &mut SshTransport,
  user: &str,
  key_blob: &[u8],
  alg: &str,
) -> Result<bool> {
  match probe_publickey(transport, user, alg, key_blob).await? {
    Some(done) => Ok(done),
    None => {
      let to_sign = build_pk_payload(&transport.session_id, user, alg, key_blob);
      let Ok(sig_blob) = agent::sign_with_agent(key_blob, alg, &to_sign).await else {
        return Ok(false);
      };
      send_signed_publickey(transport, user, alg, key_blob, &sig_blob).await
    }
  }
}

async fn try_private_key(
  transport: &mut SshTransport,
  user: &str,
  priv_key: &PrivateKey,
) -> Result<bool> {
  let key_blob = priv_key.public_key().to_bytes()?;
  let alg = publickey_auth_alg(priv_key.public_key())?;
  match probe_publickey(transport, user, alg, &key_blob).await? {
    Some(done) => Ok(done),
    None => {
      let to_sign = build_pk_payload(&transport.session_id, user, alg, &key_blob);
      let sig: Signature = priv_key
        .try_sign(&to_sign)
        .map_err(|_| Error::Crypto("ssh private key signing failed"))?;
      let mut sig_blob = Vec::with_capacity(sig.encoded_len()?);
      sig.encode(&mut sig_blob)?;
      send_signed_publickey(
        transport,
        user,
        sig.algorithm().as_str(),
        &key_blob,
        &sig_blob,
      )
      .await
    }
  }
}

async fn try_password(transport: &mut SshTransport, user: &str, password: &str) -> Result<bool> {
  let mut req = SshBuf::with_msg(SSH_MSG_USERAUTH_REQUEST);
  req.str(user);
  req.str("ssh-connection");
  req.str("password");
  req.bool(false);
  req.str(password);
  transport.send_packet(req.as_slice()).await?;

  let reply = recv_auth_reply(transport).await?;
  match reply.first().copied() {
    Some(SSH_MSG_USERAUTH_SUCCESS) => Ok(true),
    Some(SSH_MSG_USERAUTH_FAILURE) => Ok(false),
    other => Err(Error::Protocol(format!(
      "unexpected ssh password reply: {other:?}"
    ))),
  }
}
