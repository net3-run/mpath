use std::fmt::{Debug, Formatter, Result as FmtResult};

use blake3::Hash as Blake3Hash;
use mpath_codec::{Decode, Encode, Error as CodecError, Reader, Result as CodecResult, Writer};

use crate::{
  Error, Result,
  model::{KeyDeriver, Path, SubspaceId, derive_key},
  security::wipe,
};

const DOMAIN_RW_KEY: &str = "mpath/sync-rw-key/v1";
const DOMAIN_RO_KEY: &str = "mpath/sync-ro-key/v1";
const DOMAIN_NODE_ID: &str = "mpath/sync-node-id/v1";
const DOMAIN_AUTH_MAC: &str = "mpath/sync-auth-mac/v1";

const ROLE_RO: u8 = 0;
const ROLE_RW: u8 = 1;
const MAC_LEN: usize = 32;
const RO_PROOF_LEN: usize = 1 + MAC_LEN;
const RW_PROOF_LEN: usize = 1 + MAC_LEN + MAC_LEN;

/// Seeding policy enforced on peer pull requests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum SeedPolicy {
  #[default]
  Off = 0,
  GroupOnly = 1,
  Public = 2,
}

impl SeedPolicy {
  #[must_use]
  pub const fn from_u8(val: u8) -> Option<Self> {
    match val {
      0 => Some(Self::Off),
      1 => Some(Self::GroupOnly),
      2 => Some(Self::Public),
      _ => None,
    }
  }
}

impl Encode for SeedPolicy {
  fn encode(&self, w: &mut Writer<'_>) -> CodecResult<()> {
    w.u8(*self as u8)
  }
}

impl<'de> Decode<'de> for SeedPolicy {
  fn decode(r: &mut Reader<'de>) -> CodecResult<Self> {
    Self::from_u8(r.u8()?).ok_or(CodecError::Enum)
  }
}

/// Verified peer authorization state for a single sync session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthSession {
  pub peer_subspace: SubspaceId,
  pub can_read: bool,
  pub can_write: bool,
  pub can_seed: bool,
  pub scope_prefix: Path,
}

impl AuthSession {
  /// Full read-write-seed session scoped to the root path.
  #[must_use]
  pub fn full(peer_subspace: SubspaceId) -> Self {
    Self {
      peer_subspace,
      can_read: true,
      can_write: true,
      can_seed: true,
      scope_prefix: Path::root(),
    }
  }
}

/// Pluggable authentication and authorization interface for `msync`.
pub trait SyncAuth {
  /// Local node's Willow subspace identifier.
  fn local_subspace(&self) -> SubspaceId;

  /// Generates a proof binding the local identity to the peer's session `nonce`.
  fn make_hello_proof(&self, nonce: &[u8; 32]) -> Result<Vec<u8>>;

  /// Verifies a peer's `proof` against `nonce` and `subspace_id`.
  fn verify_peer(
    &self,
    nonce: &[u8; 32],
    subspace_id: SubspaceId,
    proof: &[u8],
  ) -> Result<AuthSession>;

  /// Checks whether `session` may read entries under `path`.
  fn can_read(&self, session: &AuthSession, path: &Path) -> bool {
    session.can_read && session.scope_prefix.is_prefix_of(path)
  }

  /// Checks whether `session` may write entries under `path`.
  fn can_write(&self, session: &AuthSession, path: &Path) -> bool {
    session.can_write && session.scope_prefix.is_prefix_of(path)
  }

  /// Checks whether `session` may pull verified chunks when serving under `seed_policy`.
  fn can_seed(&self, session: &AuthSession, seed_policy: SeedPolicy) -> bool {
    seed_policy != SeedPolicy::Off && session.can_seed && session.can_read
  }
}

/// Standalone shared-secret authentication (Resilio-style RW / RO secrets)
/// using BLAKE3 keyed MACs without any group or SNOVA dependency.
#[derive(Clone)]
pub struct StandaloneSecretAuth {
  rw_key: Option<[u8; 32]>,
  ro_key: [u8; 32],
  subspace: SubspaceId,
  scope_prefix: Path,
}

impl Debug for StandaloneSecretAuth {
  fn fmt(&self, f: &mut Formatter<'_>) -> FmtResult {
    f.debug_struct("StandaloneSecretAuth")
      .field("rw_key", &self.rw_key.map(|_| "[REDACTED]"))
      .field("ro_key", &"[REDACTED]")
      .field("subspace", &self.subspace)
      .field("scope_prefix", &self.scope_prefix)
      .finish()
  }
}

impl Drop for StandaloneSecretAuth {
  fn drop(&mut self) {
    if let Some(ref mut key) = self.rw_key {
      wipe(key);
    }
    wipe(&mut self.ro_key);
  }
}

impl StandaloneSecretAuth {
  /// Derives a read-write key from an arbitrary user secret.
  #[must_use]
  pub fn derive_rw_key(secret: &[u8]) -> [u8; 32] {
    derive_key(DOMAIN_RW_KEY, secret)
  }

  /// Derives the corresponding read-only key from a read-write key.
  #[must_use]
  pub fn derive_ro_key(rw_key: &[u8; 32]) -> [u8; 32] {
    derive_key(DOMAIN_RO_KEY, rw_key)
  }

  /// Derives a deterministic [`SubspaceId`] from an explicit node label or seed.
  #[must_use]
  pub fn subspace_from_seed(node_seed: &[u8]) -> SubspaceId {
    let id_bytes = derive_key(DOMAIN_NODE_ID, node_seed);
    SubspaceId::from_bytes(id_bytes)
  }

  /// Creates a read-write authenticator from an ephemeral 32-byte shared secret.
  #[must_use]
  pub fn from_raw_secret(secret: [u8; 32], node_seed: &[u8]) -> Self {
    Self::read_write(&secret, Self::subspace_from_seed(node_seed))
  }

  /// Creates a read-write authenticator from a shared secret and explicit subspace.
  #[must_use]
  pub fn read_write(secret: &[u8], subspace: SubspaceId) -> Self {
    let rw_key = Self::derive_rw_key(secret);
    let ro_key = Self::derive_ro_key(&rw_key);
    Self {
      rw_key: Some(rw_key),
      ro_key,
      subspace,
      scope_prefix: Path::root(),
    }
  }

  /// Creates a read-only authenticator from a derived read-only key.
  #[must_use]
  pub fn read_only(ro_key: [u8; 32], subspace: SubspaceId) -> Self {
    Self {
      rw_key: None,
      ro_key,
      subspace,
      scope_prefix: Path::root(),
    }
  }

  /// Creates a read-write authenticator with a deterministic subspace derived
  /// from `node_seed`.
  #[must_use]
  pub fn with_node_seed(secret: &[u8], node_seed: &[u8]) -> Self {
    Self::read_write(secret, Self::subspace_from_seed(node_seed))
  }

  /// Restricts accepted paths to `scope_prefix`.
  #[must_use]
  pub fn with_scope(mut self, scope_prefix: Path) -> Self {
    self.scope_prefix = scope_prefix;
    self
  }

  /// Returns the read-only key that can be shared with read-only subscribers.
  #[must_use]
  pub const fn ro_key(&self) -> [u8; 32] {
    self.ro_key
  }
}

impl SyncAuth for StandaloneSecretAuth {
  fn local_subspace(&self) -> SubspaceId {
    self.subspace
  }

  fn make_hello_proof(&self, nonce: &[u8; 32]) -> Result<Vec<u8>> {
    let ro_mac = compute_mac(&self.ro_key, nonce, self.subspace);
    match self.rw_key {
      Some(rw_key) => {
        let rw_mac = compute_mac(&rw_key, nonce, self.subspace);
        let mut out = Vec::with_capacity(RW_PROOF_LEN);
        out.push(ROLE_RW);
        out.extend_from_slice(&rw_mac);
        out.extend_from_slice(&ro_mac);
        Ok(out)
      }
      None => {
        let mut out = Vec::with_capacity(RO_PROOF_LEN);
        out.push(ROLE_RO);
        out.extend_from_slice(&ro_mac);
        Ok(out)
      }
    }
  }

  fn verify_peer(
    &self,
    nonce: &[u8; 32],
    subspace_id: SubspaceId,
    proof: &[u8],
  ) -> Result<AuthSession> {
    let (&role, rest) = proof.split_first().ok_or(Error::Auth)?;
    match role {
      ROLE_RW => {
        if rest.len() != MAC_LEN * 2 {
          return Err(Error::Auth);
        }
        let (rw_got, ro_got) = rest.split_at(MAC_LEN);
        if let Some(rw_key) = self.rw_key {
          let rw_expect = compute_mac(&rw_key, nonce, subspace_id);
          if ct_eq(&rw_expect, rw_got) {
            return Ok(AuthSession {
              peer_subspace: subspace_id,
              can_read: true,
              can_write: true,
              can_seed: true,
              scope_prefix: self.scope_prefix.clone(),
            });
          }
          return Err(Error::Auth);
        }
        // Read-only verifier authenticating a read-write peer via the RO tag.
        let ro_expect = compute_mac(&self.ro_key, nonce, subspace_id);
        if ct_eq(&ro_expect, ro_got) {
          return Ok(AuthSession {
            peer_subspace: subspace_id,
            can_read: true,
            can_write: false,
            can_seed: true,
            scope_prefix: self.scope_prefix.clone(),
          });
        }
        Err(Error::Auth)
      }
      ROLE_RO => {
        if rest.len() != MAC_LEN {
          return Err(Error::Auth);
        }
        let ro_expect = compute_mac(&self.ro_key, nonce, subspace_id);
        if ct_eq(&ro_expect, rest) {
          return Ok(AuthSession {
            peer_subspace: subspace_id,
            can_read: true,
            can_write: false,
            can_seed: true,
            scope_prefix: self.scope_prefix.clone(),
          });
        }
        Err(Error::Auth)
      }
      _ => Err(Error::Auth),
    }
  }
}

fn compute_mac(key: &[u8; 32], nonce: &[u8; 32], subspace: SubspaceId) -> [u8; 32] {
  let mut sub_buf = [0u8; 33];
  let sub_len = {
    let mut w = Writer::new(&mut sub_buf);
    let _ = subspace.encode(&mut w);
    w.position()
  };
  let mut deriver = KeyDeriver::new(DOMAIN_AUTH_MAC);
  deriver.update(key);
  deriver.update(nonce);
  deriver.update(&sub_buf[..sub_len]);
  deriver.finalize()
}

#[inline]
fn ct_eq(expected: &[u8; 32], actual: &[u8]) -> bool {
  let Ok(actual_arr) = <[u8; 32]>::try_from(actual) else {
    return false;
  };
  Blake3Hash::from(*expected) == Blake3Hash::from(actual_arr)
}
