use std::{env, path::Path};

use super::{
  RequestTty, SshConfigRule, SshTarget,
  cache::{default_identity_li, load_ssh_config_cached},
  home_dir,
  parse::rule_matches,
};
use crate::known_host::HostKeyPolicy;

pub(super) fn strip_brackets(host: &str) -> &str {
  host
    .strip_prefix('[')
    .and_then(|s| s.strip_suffix(']'))
    .unwrap_or(host)
}

pub(super) fn split_host_port(raw: &str) -> (String, Option<u16>) {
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

/// Parses one `ProxyJump` hop `[user@]host[:port]` (handling `[ipv6]:port`).
#[must_use]
pub fn parse_jump_spec(raw: &str) -> (Option<String>, String, Option<u16>) {
  let trimmed = raw.trim();
  let (user, host_port) = match trimmed.rsplit_once('@') {
    Some((u, hp)) if !u.is_empty() && !hp.is_empty() => (Some(u.to_string()), hp),
    _ => (None, trimmed),
  };
  let (host, port) = split_host_port(host_port);
  (user, host, port)
}

impl SshTarget {
  /// Resolves `host` against `~/.ssh/config`, applying optional CLI overrides.
  ///
  /// May perform blocking disk I/O on a cold cache. Async callers should use
  /// [`Self::resolve_async`] so the reactor core never touches the filesystem.
  #[must_use]
  pub fn resolve(
    host: &str,
    user_override: Option<&str>,
    port_override: Option<u16>,
    identity_override: Option<&Path>,
    policy_override: Option<HostKeyPolicy>,
  ) -> Self {
    let rule_li = load_ssh_config_cached();
    Self::resolve_with_rules(
      host,
      user_override,
      port_override,
      identity_override,
      policy_override,
      &rule_li,
    )
  }

  /// Resolves `host` like [`Self::resolve`], but loads and revalidates `~/.ssh/config` on the
  /// blocking pool so a reactor core never performs disk I/O.
  #[must_use]
  pub async fn resolve_async(
    host: &str,
    user_override: Option<&str>,
    port_override: Option<u16>,
    identity_override: Option<&Path>,
    policy_override: Option<HostKeyPolicy>,
  ) -> Self {
    let rule_li = super::load_ssh_config_cached_async().await;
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
    let mut proxy_jump: Option<String> = None;
    let mut request_tty: Option<RequestTty> = None;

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
      if proxy_jump.is_none() {
        proxy_jump = rule.proxy_jump.clone();
      }
      if request_tty.is_none() {
        request_tty = rule.request_tty;
      }
    }

    let proxy_jump_li: Vec<String> = proxy_jump
      .unwrap_or_default()
      .split(',')
      .map(str::trim)
      .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("none"))
      .map(str::to_string)
      .collect();

    if let Some(id_path) = identity_override {
      identity_li.insert(0, id_path.to_path_buf());
    }
    if identity_li.is_empty()
      && let Some(home) = home_dir()
    {
      identity_li.extend_from_slice(&default_identity_li(&home));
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
      proxy_jump_li,
      request_tty: request_tty.unwrap_or(RequestTty::Auto),
    }
  }
}
