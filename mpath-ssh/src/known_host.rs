use std::{
  fs::{self, OpenOptions},
  io::Write,
  path::{Path, PathBuf},
};

use hio::spawn_blocking;
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use ssh_key::{
  HashAlg, PublicKey,
  known_hosts::{Entry, HostPatterns, KnownHosts, Marker},
};
use subtle::ConstantTimeEq;

use crate::{Error, Result, config::wildcard_match_ascii_icase};

type HmacSha1 = Hmac<Sha1>;

/// Verification policy applied to remote SSH server host keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostKeyPolicy {
  /// Reject unknown or mismatched host keys (`StrictHostKeyChecking yes`).
  Strict,
  /// Trust on first use (`accept-new`), persist key, reject later mismatches.
  #[default]
  AcceptNew,
  /// Skip host key checks (`StrictHostKeyChecking no`).
  Insecure,
}

impl HostKeyPolicy {
  /// Parses CLI `--strict-host-key` value.
  pub fn parse_str(raw: &str) -> Result<Self> {
    match raw.to_ascii_lowercase().as_str() {
      "strict" | "yes" => Ok(Self::Strict),
      "accept-new" | "tofu" => Ok(Self::AcceptNew),
      "no" | "insecure" | "off" => Ok(Self::Insecure),
      _ => Err(Error::Config(format!("unknown host key policy: {raw}"))),
    }
  }
}

pub(crate) struct KnownHostCheck {
  pub(crate) host: String,
  pub(crate) hostname: String,
  pub(crate) port: u16,
  pub(crate) server_key: PublicKey,
  pub(crate) known_hosts_path: Option<PathBuf>,
  pub(crate) policy: HostKeyPolicy,
}

/// Verifies `server_key` against `known_hosts_path` according to `policy`.
///
/// Performs blocking disk I/O. Async callers must use the internal
/// `verify_known_host_pair_async` path; never call this from a reactor core.
pub fn verify_known_host(
  host: &str,
  port: u16,
  server_key: &PublicKey,
  known_hosts_path: Option<&Path>,
  policy: HostKeyPolicy,
) -> Result<()> {
  verify_known_host_pair(host, host, port, server_key, known_hosts_path, policy)
}

pub(crate) async fn verify_known_host_pair_async(req: KnownHostCheck) -> Result<()> {
  if req.policy == HostKeyPolicy::Insecure {
    return Ok(());
  }
  spawn_blocking(move || {
    verify_known_host_pair(
      &req.host,
      &req.hostname,
      req.port,
      &req.server_key,
      req.known_hosts_path.as_deref(),
      req.policy,
    )
  })
  .await?
}

pub(crate) fn verify_known_host_pair(
  host: &str,
  hostname: &str,
  port: u16,
  server_key: &PublicKey,
  known_hosts_path: Option<&Path>,
  policy: HostKeyPolicy,
) -> Result<()> {
  if policy == HostKeyPolicy::Insecure {
    return Ok(());
  }

  let host_norm = validate_host_token(host)?;
  let hostname_norm = validate_host_token(hostname)?;
  let fp = server_key.fingerprint(HashAlg::Sha256).to_string();
  let write_label = host_label(&hostname_norm, port);

  let Some(path) = known_hosts_path else {
    return Err(Error::HostKeyUnknown {
      host: write_label,
      fingerprint: fp,
    });
  };

  let probe_li = [
    Some(host_norm.as_str()),
    (hostname_norm != host_norm).then_some(hostname_norm.as_str()),
  ];

  if path.exists() {
    let raw = fs::read_to_string(path)?;
    let mut matched = false;
    let mut mismatch_host: Option<String> = None;
    for item in KnownHosts::new(&raw) {
      let Ok(entry) = item else {
        continue;
      };
      let hit_host = probe_li
        .iter()
        .flatten()
        .copied()
        .find(|h| entry_matches(&entry, h, port));
      let Some(matched_h) = hit_host else {
        continue;
      };
      let mismatch_label = host_label(matched_h, port);
      if entry.marker() == Some(&Marker::Revoked) {
        if entry.public_key().key_data() == server_key.key_data() {
          return Err(Error::HostKeyMismatch {
            host: mismatch_label,
            actual: fp,
          });
        }
        continue;
      }
      if entry.marker() == Some(&Marker::CertAuthority) {
        continue;
      }
      if entry.public_key().key_data() == server_key.key_data() {
        matched = true;
      } else if mismatch_host.is_none() {
        mismatch_host = Some(mismatch_label);
      }
    }
    if matched {
      return Ok(());
    }
    if let Some(host) = mismatch_host {
      return Err(Error::HostKeyMismatch { host, actual: fp });
    }
  }

  if policy == HostKeyPolicy::Strict {
    return Err(Error::HostKeyUnknown {
      host: write_label,
      fingerprint: fp,
    });
  }

  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent)?;
  }
  let mut line = String::new();
  line.push_str(&write_label);
  line.push(' ');
  line.push_str(&server_key.to_openssh()?);
  line.push('\n');
  let mut f = OpenOptions::new().create(true).append(true).open(path)?;
  // Best-effort advisory lock: serializes concurrent trust-on-first-use appends and is
  // released when the handle drops.
  let _ = f.lock();
  f.write_all(line.as_bytes())?;
  Ok(())
}

fn validate_host_token(raw: &str) -> Result<String> {
  if raw.is_empty()
    || raw.starts_with('@')
    || raw.bytes().any(|b| {
      b <= 0x20 || b == 0x7f || matches!(b, b',' | b'*' | b'?' | b'!' | b'[' | b']' | b'|')
    })
  {
    return Err(Error::Protocol("invalid ssh host name token".into()));
  }
  Ok(raw.to_ascii_lowercase())
}

fn host_label(host: &str, port: u16) -> String {
  if port == 22 {
    host.to_string()
  } else {
    format!("[{host}]:{port}")
  }
}

fn entry_matches(entry: &Entry, host: &str, port: u16) -> bool {
  let target = host_label(host, port);
  match entry.host_patterns() {
    HostPatterns::Patterns(pattern_li) => {
      let mut hit = false;
      for pat in pattern_li {
        if let Some(neg) = pat.strip_prefix('!') {
          if pattern_match_host(neg, &target, host, port) {
            return false;
          }
        } else if pattern_match_host(pat, &target, host, port) {
          hit = true;
        }
      }
      hit
    }
    HostPatterns::HashedName { salt, hash } => {
      let Ok(mut mac) = HmacSha1::new_from_slice(salt) else {
        return false;
      };
      mac.update(target.as_bytes());
      mac
        .finalize()
        .into_bytes()
        .as_slice()
        .ct_eq(hash.as_slice())
        .unwrap_u8()
        == 1
    }
  }
}

fn pattern_match_host(pat: &str, target: &str, host: &str, port: u16) -> bool {
  if pat.starts_with('[') {
    wildcard_match_ascii_icase(pat, target)
  } else if port == 22 {
    wildcard_match_ascii_icase(pat, host)
  } else {
    false
  }
}
