use std::{
  cell::RefCell,
  env, fs,
  mem::take,
  path::{Path, PathBuf},
  rc::Rc,
  time::SystemTime,
};

use qio::spawn_blocking;

use crate::known_host::HostKeyPolicy;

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

const MAX_INCLUDE_DEPTH: usize = 8;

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

/// Parses OpenSSH config text into ordered [`SshConfigRule`] stanzas, resolving any `Include`
/// directives relative to `~/.ssh` when present.
#[must_use]
pub fn parse_ssh_config(txt: &str) -> Vec<SshConfigRule> {
  let base_dir = home_dir().map(|h| h.join(".ssh"));
  parse_ssh_config_in_dir(txt, base_dir.as_deref())
}

/// Parses OpenSSH config text, resolving relative `Include` globs against `ssh_dir_opt`.
#[must_use]
pub fn parse_ssh_config_in_dir(txt: &str, ssh_dir_opt: Option<&Path>) -> Vec<SshConfigRule> {
  let mut visited = Vec::new();
  parse_ssh_config_inner(txt, ssh_dir_opt, 0, &mut visited)
}

fn new_host_rule(pattern_li: Vec<String>) -> SshConfigRule {
  SshConfigRule {
    pattern_li,
    hostname: None,
    user: None,
    port: None,
    identity_li: Vec::new(),
    strict_host_key: None,
    proxy_jump: None,
    request_tty: None,
  }
}

fn parse_ssh_config_inner(
  txt: &str,
  ssh_dir_opt: Option<&Path>,
  depth: usize,
  visited: &mut Vec<PathBuf>,
) -> Vec<SshConfigRule> {
  let mut rule_li = Vec::new();
  let mut cur: Option<SshConfigRule> = Some(new_host_rule(vec!["*".to_string()]));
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
      cur = Some(new_host_rule(
        trim_quotes(val)
          .split_whitespace()
          .map(str::to_string)
          .collect(),
      ));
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
    if lower == "include" && !in_match {
      if seen_host && let Some(prev) = cur.take() {
        rule_li.push(prev);
      }
      if depth < MAX_INCLUDE_DEPTH {
        for pat in split_include_patterns(val) {
          for inc_path in expand_include_pattern(&pat, ssh_dir_opt) {
            let key_path = fs::canonicalize(&inc_path).unwrap_or(inc_path);
            if visited.contains(&key_path) {
              continue;
            }
            visited.push(key_path.clone());
            if let Ok(inc_txt) = fs::read_to_string(&key_path) {
              rule_li.extend(parse_ssh_config_inner(
                &inc_txt,
                ssh_dir_opt.or_else(|| key_path.parent()),
                depth + 1,
                visited,
              ));
            }
          }
        }
      }
      continue;
    }
    if in_match {
      continue;
    }
    // Only `Include` needs the quoted form to keep spaces inside a path; every other value is
    // unquoted so `HostName="10.0.0.1"` style configs read the same as bare ones.
    let val = trim_quotes(val);
    let Some(rule) = cur.as_mut() else {
      continue;
    };
    match lower.as_str() {
      "hostname" if rule.hostname.is_none() => rule.hostname = Some(val.to_string()),
      "user" if rule.user.is_none() => rule.user = Some(val.to_string()),
      "port" if rule.port.is_none() => rule.port = val.parse::<u16>().ok(),
      "identityfile" => rule.identity_li.push(expand_tilde(val)),
      "proxyjump" if rule.proxy_jump.is_none() => {
        let v = if val.eq_ignore_ascii_case("none") {
          String::new()
        } else {
          val.to_string()
        };
        rule.proxy_jump = Some(v);
      }
      "stricthostkeychecking" if rule.strict_host_key.is_none() => {
        rule.strict_host_key = match val.to_ascii_lowercase().as_str() {
          "no" | "off" => Some(HostKeyPolicy::Insecure),
          "accept-new" => Some(HostKeyPolicy::AcceptNew),
          "yes" | "ask" => Some(HostKeyPolicy::Strict),
          _ => None,
        };
      }
      "requesttty" if rule.request_tty.is_none() => {
        rule.request_tty = match val.to_ascii_lowercase().as_str() {
          "no" => Some(RequestTty::No),
          "yes" => Some(RequestTty::Yes),
          "force" => Some(RequestTty::Force),
          "auto" => Some(RequestTty::Auto),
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

fn split_include_patterns(val: &str) -> Vec<String> {
  let mut out = Vec::new();
  let mut cur = String::new();
  let mut in_quote = false;
  for ch in val.chars() {
    if ch == '"' {
      in_quote = !in_quote;
    } else if ch.is_whitespace() && !in_quote {
      if !cur.is_empty() {
        out.push(take(&mut cur));
      }
    } else {
      cur.push(ch);
    }
  }
  if !cur.is_empty() {
    out.push(cur);
  }
  out
}

fn expand_include_pattern(raw_pat: &str, ssh_dir_opt: Option<&Path>) -> Vec<PathBuf> {
  let expanded = expand_tilde(raw_pat);
  let full_pat = if expanded.is_absolute() {
    expanded
  } else if let Some(base) = ssh_dir_opt {
    base.join(expanded)
  } else {
    expanded
  };
  let Some(pat_str) = full_pat.to_str() else {
    return Vec::new();
  };
  if !pat_str.contains('*') && !pat_str.contains('?') {
    return full_pat.is_file().then_some(full_pat).into_iter().collect();
  }
  let Some(parent) = full_pat.parent() else {
    return Vec::new();
  };
  let Some(file_pat) = full_pat.file_name().and_then(|s| s.to_str()) else {
    return Vec::new();
  };
  let Ok(dir_rd) = fs::read_dir(parent) else {
    return Vec::new();
  };
  let mut match_li = Vec::new();
  for entry in dir_rd.flatten() {
    let p = entry.path();
    let Some(name) = entry.file_name().to_str().map(str::to_string) else {
      continue;
    };
    if name.starts_with('.') && !file_pat.starts_with('.') {
      continue;
    }
    if wildcard_match(file_pat, &name) && p.is_file() {
      match_li.push(p);
    }
  }
  match_li.sort();
  match_li
}

struct CachedSshConfig {
  cfg_path: PathBuf,
  stamp_li: Vec<(PathBuf, Option<SystemTime>)>,
  rule_li: Rc<Vec<SshConfigRule>>,
}

thread_local! {
  static SSH_CFG_CACHE: RefCell<Option<CachedSshConfig>> = const { RefCell::new(None) };
}

fn read_mtime(path: &Path) -> Option<SystemTime> {
  fs::metadata(path).ok().and_then(|m| m.modified().ok())
}

fn stamps_fresh(stamp_li: &[(PathBuf, Option<SystemTime>)]) -> bool {
  !stamp_li.is_empty() && stamp_li.iter().all(|(p, mt)| read_mtime(p) == *mt)
}

fn load_ssh_config_with_stamps(
  ssh_dir: &Path,
  path: &Path,
) -> (Vec<(PathBuf, Option<SystemTime>)>, Vec<SshConfigRule>) {
  match fs::read_to_string(path) {
    Ok(txt) => {
      let key_path = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
      let mut visited = vec![key_path];
      let rule_li = parse_ssh_config_inner(&txt, Some(ssh_dir), 0, &mut visited);
      let mut stamp_li = Vec::with_capacity(visited.len() + 1);
      stamp_li.push((path.to_path_buf(), read_mtime(path)));
      for p in visited {
        if p != path {
          let mt = read_mtime(&p);
          stamp_li.push((p, mt));
        }
      }
      (stamp_li, rule_li)
    }
    Err(_) => (vec![(path.to_path_buf(), None)], Vec::new()),
  }
}

fn load_ssh_config_cached() -> Rc<Vec<SshConfigRule>> {
  let Some(home) = home_dir() else {
    return Rc::new(Vec::new());
  };
  let ssh_dir = home.join(".ssh");
  let path = ssh_dir.join("config");
  if let Some(hit) = SSH_CFG_CACHE.with(|cell| {
    let borrow = cell.borrow();
    let cached = borrow.as_ref()?;
    (cached.cfg_path == path && stamps_fresh(&cached.stamp_li)).then(|| Rc::clone(&cached.rule_li))
  }) {
    return hit;
  }
  let (stamp_li, rule_li) = load_ssh_config_with_stamps(&ssh_dir, &path);
  let rc = Rc::new(rule_li);
  SSH_CFG_CACHE.with(|cell| {
    *cell.borrow_mut() = Some(CachedSshConfig {
      cfg_path: path,
      stamp_li,
      rule_li: Rc::clone(&rc),
    });
  });
  rc
}

pub(crate) async fn load_ssh_config_cached_async() -> Rc<Vec<SshConfigRule>> {
  let Some(home) = home_dir() else {
    return Rc::new(Vec::new());
  };
  let ssh_dir = home.join(".ssh");
  let path = ssh_dir.join("config");
  let cached_pair = SSH_CFG_CACHE.with(|cell| {
    let borrow = cell.borrow();
    borrow
      .as_ref()
      .filter(|c| c.cfg_path == path)
      .map(|c| (c.stamp_li.clone(), Rc::clone(&c.rule_li)))
  });
  let check_path = path.clone();
  let cached_stamps = cached_pair.as_ref().map(|(s, _)| s.clone());
  let loaded = spawn_blocking(move || {
    if let Some(stamps) = cached_stamps
      && stamps_fresh(&stamps)
    {
      return None;
    }
    Some(load_ssh_config_with_stamps(&ssh_dir, &check_path))
  })
  .await;

  match loaded {
    Ok(Some((stamp_li, rule_li))) => {
      let rc = Rc::new(rule_li);
      SSH_CFG_CACHE.with(|cell| {
        *cell.borrow_mut() = Some(CachedSshConfig {
          cfg_path: path,
          stamp_li,
          rule_li: Rc::clone(&rc),
        });
      });
      rc
    }
    Ok(None) => cached_pair
      .map(|(_, r)| r)
      .unwrap_or_else(|| Rc::new(Vec::new())),
    // The blocking pool can fail transiently; stale rules are better than silently dropping a
    // host's configuration.
    Err(_) => cached_pair
      .map(|(_, r)| r)
      .unwrap_or_else(|| Rc::new(Vec::new())),
  }
}

/// Loads rules from `~/.ssh/config` (recursively expanding `Include` files) if readable.
#[must_use]
pub fn load_ssh_config() -> Vec<SshConfigRule> {
  (*load_ssh_config_cached()).clone()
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
    let rule_li = load_ssh_config_cached_async().await;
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

/// Cuts a comment off a configuration line.
///
/// `#` only opens a comment when it starts the line or follows whitespace and is not inside a
/// double-quoted value, so paths such as `/tmp/key#1` survive while quoted `"a#b"` and
/// backslash-escaped `\"` stay intact.
fn strip_comment(line: &str) -> &str {
  let bytes = line.as_bytes();
  let mut in_quote = false;
  let mut escaped = false;
  for (idx, &b) in bytes.iter().enumerate() {
    if escaped {
      escaped = false;
      continue;
    }
    match b {
      b'\\' => escaped = true,
      b'"' => in_quote = !in_quote,
      b'#' if !in_quote && (idx == 0 || bytes[idx - 1].is_ascii_whitespace()) => {
        return &line[..idx];
      }
      _ => {}
    }
  }
  line
}

/// Splits `Key value`, `Key=value` or `Key = value` at the first separator outside quotes.
///
/// `=` inside the value (for example `User=a=b`) is preserved because scanning stops at the
/// first separator, and a quoted value may itself contain spaces and `=`.
fn split_kv(line: &str) -> Option<(&str, &str)> {
  let trimmed = line.trim();
  let bytes = trimmed.as_bytes();
  let mut in_quote = false;
  let mut escaped = false;
  let mut sep = None;
  for (idx, &b) in bytes.iter().enumerate() {
    if escaped {
      escaped = false;
      continue;
    }
    match b {
      b'\\' => escaped = true,
      b'"' => in_quote = !in_quote,
      b'=' | b' ' | b'\t' | b'\r' if !in_quote => {
        sep = Some((idx, b == b'='));
        break;
      }
      _ => {}
    }
  }
  let (sep_idx, is_eq) = sep?;
  let k = &trimmed[..sep_idx];
  if k.is_empty() {
    return None;
  }
  let mut rest = &trimmed[sep_idx + usize::from(is_eq)..];
  if !is_eq && let Some(after_eq) = rest.trim_start().strip_prefix('=') {
    rest = after_eq;
  }
  let v = rest.trim();
  (!v.is_empty()).then_some((k, v))
}

/// Removes one pair of surrounding double quotes unless an unescaped quote remains inside.
fn trim_quotes(s: &str) -> &str {
  let bytes = s.as_bytes();
  let Some(inner) = bytes
    .strip_prefix(b"\"")
    .and_then(|b| b.strip_suffix(b"\""))
  else {
    return s;
  };
  let mut escaped = false;
  for &b in inner {
    if escaped {
      escaped = false;
    } else if b == b'\\' {
      escaped = true;
    } else if b == b'"' {
      return s;
    }
  }
  &s[1..s.len() - 1]
}

thread_local! {
  static DEFAULT_IDENTITY_CACHE: RefCell<Option<(PathBuf, Rc<Vec<PathBuf>>)>> =
    const { RefCell::new(None) };
}

/// Cached list of the default OpenSSH identity files present for `home`.
fn default_identity_li(home: &Path) -> Rc<Vec<PathBuf>> {
  DEFAULT_IDENTITY_CACHE.with(|cell| {
    let mut slot = cell.borrow_mut();
    if let Some((cached_home, li)) = slot.as_ref()
      && cached_home == home
    {
      return Rc::clone(li);
    }
    let li = Rc::new(
      ["id_ed25519", "id_ecdsa", "id_rsa"]
        .into_iter()
        .map(|name| home.join(".ssh").join(name))
        .filter(|path| path.is_file())
        .collect::<Vec<_>>(),
    );
    *slot = Some((home.to_path_buf(), Rc::clone(&li)));
    li
  })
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
