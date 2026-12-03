//! Reusable mock SSHv2 server harness for `mpath-ssh` integration tests.
//!
//! Enabled by the `test-util` feature. The harness performs banner exchange,
//! `curve25519-sha256` KEX, host-key signing, and public-key userauth using the
//! same crypto crates as the client, then exposes the post-auth session for
//! channel/rekey/forwarding scenarios.

use crate::Error;
mod cipher;
mod server;
mod wire;

pub use cipher::{MockCipher, derive_kex_bytes};
pub use server::{ChannelOpen, CtlEchoCfg, MockControlChannel, MockSshServer, MockSshSession};
use ssh_key::{LineEnding, PrivateKey, PublicKey, private::Ed25519Keypair};
pub use wire::{MockSshBuf, MockSshReader};

pub use crate::client::expand_proxy_jump_chain;

/// Deterministic Ed25519 identity shared by mock SSH tests.
///
/// Hiding key material construction lets downstream test crates drop their own
/// `ssh-key`/`x25519-dalek` dev-dependencies while still provisioning an
/// OpenSSH identity file for the client under test.
pub struct MockIdentity {
  key: PrivateKey,
  pem: String,
}

impl MockIdentity {
  /// Builds an identity whose Ed25519 seed is `[seed; 32]`.
  pub fn new(seed: u8) -> crate::Result<Self> {
    let key = PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]));
    let pem = key
      .to_openssh(LineEnding::LF)
      .map_err(|_| Error::Crypto("mock identity encoding failed"))?
      .to_string();
    Ok(Self { key, pem })
  }

  #[must_use]
  pub fn key(&self) -> &PrivateKey {
    &self.key
  }

  #[must_use]
  pub fn public_key(&self) -> PublicKey {
    self.key.public_key().clone()
  }

  #[must_use]
  pub fn pem(&self) -> &str {
    &self.pem
  }
}
