//! Session key material and link-layer AEAD wrapping.
//!
//! `msync` non-SSH transports wrap every UDP/TCP link in directional
//! AES-256-GCM (`ObfsLink`) derived from the shared session secret, so a
//! passive or active attacker cannot forge `Tombstone` frames or read file
//! payloads. Key material is redacted from `Debug` output and wiped on drop.

use core::{
  ptr::write_volatile,
  sync::atomic::{Ordering, compiler_fence},
};
use std::fmt;

use mpath_boot::AeadCarrier;
use mpath_hio::{HioLink, HioUdpLink, SlabPage};
use mpath_obfs::{ObfsKey, ObfsLink};

use crate::model::derive_key;

const DOMAIN_DATA_SID: &str = "mpath/msync-data-sid/v1";
const DOMAIN_DATA_C2S: &str = "mpath/msync-data-c2s/v1";
const DOMAIN_DATA_S2C: &str = "mpath/msync-data-s2c/v1";

/// Built-in development secret used by the library default and
/// `--insecure-dev-secret`; never used when an explicit secret is supplied.
pub const DEV_SECRET: &[u8] = b"msync-default-secret";

/// AEAD-protected link type used by every non-SSH `msync` transport.
pub type SecureLink = ObfsLink<HioLink, SlabPage>;

/// Best-effort volatile wipe of secret bytes (`Drop` cannot be elided).
pub(crate) fn wipe(bytes: &mut [u8]) {
  for byte in bytes.iter_mut() {
    // SAFETY: `byte` is a valid, uniquely borrowed `u8`.
    unsafe { write_volatile(byte, 0) };
  }
  compiler_fence(Ordering::SeqCst);
}

/// Directional AES-256-GCM session keys plus the 16-byte obfuscation session id.
pub struct SessionKey {
  sid: [u8; 16],
  c2s: [u8; 32],
  s2c: [u8; 32],
}

impl Clone for SessionKey {
  fn clone(&self) -> Self {
    Self {
      sid: self.sid,
      c2s: self.c2s,
      s2c: self.s2c,
    }
  }
}

impl fmt::Debug for SessionKey {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.write_str("SessionKey([REDACTED])")
  }
}

impl Drop for SessionKey {
  fn drop(&mut self) {
    wipe(&mut self.sid);
    wipe(&mut self.c2s);
    wipe(&mut self.s2c);
  }
}

impl SessionKey {
  /// Derives domain-separated session id and directional keys from `secret`.
  #[must_use]
  pub fn derive(secret: &[u8]) -> Self {
    let sid_hash = derive_key(DOMAIN_DATA_SID, secret);
    let mut sid = [0u8; 16];
    sid.copy_from_slice(&sid_hash[..16]);
    Self {
      sid,
      c2s: derive_key(DOMAIN_DATA_C2S, secret),
      s2c: derive_key(DOMAIN_DATA_S2C, secret),
    }
  }

  /// Deterministic development key for in-process library tests.
  #[must_use]
  pub fn dev() -> Self {
    Self::derive(DEV_SECRET)
  }

  /// Resolves the configured key, warning when callers rely on the public
  /// development default instead of supplying an explicit secret.
  #[must_use]
  pub fn resolve(key: &Option<Self>) -> Self {
    key.clone().unwrap_or_else(|| {
      log::warn!("SyncConfig.session_key is None; using the public development secret");
      Self::dev()
    })
  }

  /// Wraps a UDP link for a client (`tx = c2s`) or server (`tx = s2c`).
  #[must_use]
  pub fn wrap_udp(&self, link: HioUdpLink, is_client: bool) -> SecureLink {
    let (tx_key, rx_key) = if is_client {
      (self.c2s, self.s2c)
    } else {
      (self.s2c, self.c2s)
    };
    ObfsLink::new_aead256(
      HioLink::Udp(link),
      ObfsKey::from_uuid(self.sid),
      tx_key,
      rx_key,
      is_client,
    )
  }

  /// Builds the matching `mpath-boot` control-plane carrier.
  #[must_use]
  pub fn aead_carrier(&self, is_client: bool) -> AeadCarrier {
    if is_client {
      AeadCarrier::client(self.sid, self.c2s, self.s2c)
    } else {
      AeadCarrier::server(self.sid, self.c2s, self.s2c)
    }
  }
}
