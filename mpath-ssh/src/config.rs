use std::{
  env, fs,
  path::{Path, PathBuf},
};

use crate::known_hosts::HostKeyPolicy;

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
      if let Some(host) = left.strip_prefix('@') {
        let _ = host;
      } else if !left.is_empty() {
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

fn strip_brackets(host: &str) -> &str {
  host
    .strip_prefix('[')
    .and_then(|s| s.strip_suffix(']'))
    .unwrap_or(host)
}

fn split_host_port(raw: &str) -> (String, Option<u16>) {
  if let Some(after) = raw.strip_prefix('[')
    && let Some((host, tail)) = after.split_once(']')
  {
    let port = tail.strip_prefix(':').and_then(|p| p.parse::<u16>().ok());
    return (host.to_string(), port);
  }
  if let Some((host, port_str)) = raw.rsplit_once(':')
    && !host.contains(':')
    && let Ok(port) = port_str.parse::<u16>()
  {
    return (host.to_string(), Some(port));
  }
  (raw.to_string(), None)
}

/// Parses OpenSSH config text into ordered [`SshConfigRule`] stanzas.
#[must_use]
pub fn parse_ssh_config(txt: &str) -> Vec<SshConfigRule> {
  let mut rule_li = Vec::new();
  let mut cur: Option<SshConfigRule> = Some(SshConfigRule {
    pattern_li: vec!["*".to_string()],
    hostname: None,
    user: None,
    port: None,
    identity_li: Vec::new(),
    strict_host_key: None,
  });
  let mut pre_global: Option<SshConfigRule> = None;
  let mut in_match = false;
  let mut seen_host = false;

  for raw_line in txt.lines() {
    let line = strip_comment(raw_line).trim();
    if line.is_empty() {
      continue;
    }
    let Some((key, val)) = split_kv(line) else {
      continue;
    };
    let lower = key.to_ascii_lowercase();
    if lower == "host" {
      if let Some(prev) = cur.take() {
        if seen_host {
          rule_li.push(prev);
        } else {
          pre_global = Some(prev);
        }
      }
      seen_host = true;
      in_match = false;
      cur = Some(SshConfigRule {
        pattern_li: val.split_whitespace().map(str::to_string).collect(),
        hostname: None,
        user: None,
        port: None,
        identity_li: Vec::new(),
        strict_host_key: None,
      });
      continue;
    }
    if lower == "match" {
      if let Some(prev) = cur.take() {
        if seen_host {
          rule_li.push(prev);
        } else {
          pre_global = Some(prev);
        }
      }
      seen_host = true;
      in_match = true;
      continue;
    }
    if in_match {
      continue;
    }
    let Some(rule) = cur.as_mut() else {
      continue;
    };
    match lower.as_str() {
      "hostname" if rule.hostname.is_none() => rule.hostname = Some(val.to_string()),
      "user" if rule.user.is_none() => rule.user = Some(val.to_string()),
      "port" if rule.port.is_none() => rule.port = val.parse::<u16>().ok(),
      "identityfile" => rule.identity_li.push(expand_tilde(val)),
      "stricthostkeychecking" if rule.strict_host_key.is_none() => {
        rule.strict_host_key = match val.to_ascii_lowercase().as_str() {
          "no" | "off" => Some(HostKeyPolicy::Insecure),
          "accept-new" => Some(HostKeyPolicy::AcceptNew),
          "yes" | "ask" => Some(HostKeyPolicy::Strict),
          _ => None,
        };
      }
      _ => {}
    }
  }
  if let Some(last) = cur {
    if seen_host {
      rule_li.push(last);
    } else {
      pre_global = Some(last);
    }
  }
  if let Some(g) = pre_global {
    rule_li.push(g);
  }
  rule_li
}

/// Loads rules from `~/.ssh/config` if readable.
#[must_use]
pub fn load_ssh_config() -> Vec<SshConfigRule> {
  let Some(home) = home_dir() else {
    return Vec::new();
  };
  let path = home.join(".ssh/config");
  match fs::read_to_string(path) {
    Ok(txt) => parse_ssh_config(&txt),
    Err(_) => Vec::new(),
  }
}

impl SshTarget {
  /// Resolves `host` against `~/.ssh/config`, applying optional CLI overrides.
  #[must_use]
  pub fn resolve(
    host: &str,
    user_override: Option<&str>,
    port_override: Option<u16>,
    identity_override: Option<&Path>,
    policy_override: Option<HostKeyPolicy>,
  ) -> Self {
    let rule_li = load_ssh_config();
    Self::resolve_with_rules(
      host,
      user_override,
      port_override,
      identity_override,
      policy_override,
      &rule_li,
    )
  }

  /// Resolves `host` using an explicit slice of [`SshConfigRule`] stanzas.
  #[must_use]
  pub fn resolve_with_rules(
    host: &str,
    user_override: Option<&str>,
    port_override: Option<u16>,
    identity_override: Option<&Path>,
    policy_override: Option<HostKeyPolicy>,
    rule_li: &[SshConfigRule],
  ) -> Self {
    let mut hostname: Option<String> = None;
    let mut user: Option<String> = None;
    let mut port: Option<u16> = None;
    let mut identity_li = Vec::new();
    let mut policy: Option<HostKeyPolicy> = None;

    for rule in rule_li {
      if !rule_matches(&rule.pattern_li, host) {
        continue;
      }
      if hostname.is_none() {
        hostname = rule.hostname.clone();
      }
      if user.is_none() {
        user = rule.user.clone();
      }
      if port.is_none() {
        port = rule.port;
      }
      for id_path in &rule.identity_li {
        if !identity_li.contains(id_path) {
          identity_li.push(id_path.clone());
        }
      }
      if policy.is_none() {
        policy = rule.strict_host_key;
      }
    }

    if let Some(id_path) = identity_override {
      identity_li.insert(0, id_path.to_path_buf());
    }
    if identity_li.is_empty()
      && let Some(home) = home_dir()
    {
      for default_name in ["id_ed25519", "id_ecdsa", "id_rsa"] {
        let p = home.join(".ssh").join(default_name);
        if p.exists() {
          identity_li.push(p);
        }
      }
    }

    let known_hosts_path = home_dir().map(|h| h.join(".ssh").join("known_hosts"));
    let default_user = env::var("USER")
      .or_else(|_| env::var("USERNAME"))
      .unwrap_or_else(|_| "root".to_string());

    Self {
      host: host.to_string(),
      hostname: hostname.unwrap_or_else(|| host.to_string()),
      port: port_override.or(port).unwrap_or(22),
      user: user_override
        .map(str::to_string)
        .or(user)
        .unwrap_or(default_user),
      identity_li,
      host_key_policy: policy_override
        .or(policy)
        .unwrap_or(HostKeyPolicy::AcceptNew),
      known_hosts_path,
    }
  }
}

pub(crate) fn home_dir() -> Option<PathBuf> {
  env::var_os("HOME")
    .or_else(|| env::var_os("USERPROFILE"))
    .map(PathBuf::from)
}

fn expand_tilde(raw: &str) -> PathBuf {
  if raw == "~"
    && let Some(home) = home_dir()
  {
    return home;
  }
  if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\"))
    && let Some(home) = home_dir()
  {
    return home.join(rest);
  }
  PathBuf::from(raw)
}

fn strip_comment(line: &str) -> &str {
  match line.split_once('#') {
    Some((head, _)) => head,
    None => line,
  }
}

fn split_kv(line: &str) -> Option<(&str, &str)> {
  if let Some((k, v)) = line.split_once('=') {
    return Some((k.trim(), trim_quotes(v.trim())));
  }
  let mut iter = line.splitn(2, char::is_whitespace);
  let k = iter.next()?.trim();
  let v = trim_quotes(iter.next()?.trim());
  if k.is_empty() || v.is_empty() {
    None
  } else {
    Some((k, v))
  }
}

fn trim_quotes(s: &str) -> &str {
  if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
    &s[1..s.len() - 1]
  } else {
    s
  }
}

fn rule_matches(pattern_li: &[String], host: &str) -> bool {
  let mut matched = false;
  for pat in pattern_li {
    if let Some(neg) = pat.strip_prefix('!') {
      if wildcard_match(neg, host) {
        return false;
      }
    } else if wildcard_match(pat, host) {
      matched = true;
    }
  }
  matched
}

pub(crate) fn wildcard_match(pat: &str, text: &str) -> bool {
  let p = pat.as_bytes();
  let t = text.as_bytes();
  let (mut pi, mut ti) = (0usize, 0usize);
  let (mut star_p, mut star_t) = (None::<usize>, 0usize);

  while ti < t.len() {
    if pi < p.len() && (p[pi] == b'?' || p[pi] == t[ti]) {
      pi += 1;
      ti += 1;
    } else if pi < p.len() && p[pi] == b'*' {
      star_p = Some(pi);
      pi += 1;
      star_t = ti;
    } else if let Some(sp) = star_p {
      pi = sp + 1;
      star_t += 1;
      ti = star_t;
    } else {
      return false;
    }
  }
  while pi < p.len() && p[pi] == b'*' {
    pi += 1;
  }
  pi == p.len()
}
