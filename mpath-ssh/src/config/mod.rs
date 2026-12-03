use std::{env, path::PathBuf};

use crate::known_host::HostKeyPolicy;

mod cache;
mod parse;
mod target;

pub use cache::load_ssh_config;
pub(crate) use cache::load_ssh_config_cached_async;
pub(crate) use parse::wildcard_match_ascii_icase;
pub use parse::{parse_ssh_config, parse_ssh_config_in_dir};
pub use target::parse_jump_spec;
use target::{split_host_port, strip_brackets};

/// Parsed endpoint specification (local filesystem path or remote SSH location).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteSpec {
  Local(PathBuf),
  Remote {
    user: Option<String>,
    host: String,
    port: Option<u16>,
    path: String,
  },
}

/// OpenSSH `RequestTTY` directive value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RequestTty {
  #[default]
  Auto,
  No,
  Yes,
  Force,
}

/// Resolved SSH connection target after applying `~/.ssh/config` rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshTarget {
  pub host: String,
  pub hostname: String,
  pub port: u16,
  pub user: String,
  pub identity_li: Vec<PathBuf>,
  pub host_key_policy: HostKeyPolicy,
  pub known_hosts_path: Option<PathBuf>,
  pub proxy_jump_li: Vec<String>,
  pub request_tty: RequestTty,
}

/// One `Host ...` stanza from an OpenSSH configuration file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshConfigRule {
  pub pattern_li: Vec<String>,
  pub hostname: Option<String>,
  pub user: Option<String>,
  pub port: Option<u16>,
  pub identity_li: Vec<PathBuf>,
  pub strict_host_key: Option<HostKeyPolicy>,
  pub proxy_jump: Option<String>,
  pub request_tty: Option<RequestTty>,
}

/// Parses `user@host:path`, `[ipv6]:path`, `host:path`, or local paths cleanly.
#[must_use]
pub fn parse_remote_spec(raw: &str) -> RemoteSpec {
  // Strip `ssh://` prefix when provided explicitly.
  if let Some(rest) = raw.strip_prefix("ssh://") {
    let (auth_host, path) = match rest.find('/') {
      Some(idx) => (&rest[..idx], rest[idx..].to_string()),
      None => (rest, ".".to_string()),
    };
    let (user, host_port) = match auth_host.split_once('@') {
      Some((u, h)) if !u.is_empty() => (Some(u.to_string()), h),
      _ => (None, auth_host),
    };
    let (host, port) = split_host_port(host_port);
    return RemoteSpec::Remote {
      user,
      host,
      port,
      path,
    };
  }

  // Handle `[ipv6]:path` syntax before general `host:path`.
  if let Some(after_bracket) = raw.strip_prefix('[')
    && let Some((host, tail)) = after_bracket.split_once(']')
    && let Some(path) = tail.strip_prefix(':')
  {
    return RemoteSpec::Remote {
      user: None,
      host: host.to_string(),
      port: None,
      path: path.to_string(),
    };
  }

  // Distinguish Windows drive prefixes (`C:\...` / `./...` / `/...`) from `host:path`.
  if let Some((left, right)) = raw.split_once(':') {
    let is_windows_drive = left.len() == 1 && (right.starts_with('\\') || right.starts_with('/'));
    let is_local_path = left.is_empty() || left.contains('/') || left.contains('\\');
    if !is_windows_drive && !is_local_path {
      if let Some((user, host_part)) = left.split_once('@')
        && !user.is_empty()
        && !host_part.is_empty()
      {
        return RemoteSpec::Remote {
          user: Some(user.to_string()),
          host: strip_brackets(host_part).to_string(),
          port: None,
          path: if right.is_empty() {
            ".".to_string()
          } else {
            right.to_string()
          },
        };
      }
      if !left.starts_with('@') && !left.is_empty() {
        return RemoteSpec::Remote {
          user: None,
          host: left.to_string(),
          port: None,
          path: if right.is_empty() {
            ".".to_string()
          } else {
            right.to_string()
          },
        };
      }
    }
  }

  RemoteSpec::Local(PathBuf::from(raw))
}

pub(crate) fn home_dir() -> Option<PathBuf> {
  env::var_os("HOME")
    .or_else(|| env::var_os("USERPROFILE"))
    .map(PathBuf::from)
}
