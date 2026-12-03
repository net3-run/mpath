use std::{
  fs,
  mem::take,
  path::{Path, PathBuf},
};

use super::{RequestTty, SshConfigRule, home_dir};
use crate::known_host::HostKeyPolicy;

const MAX_INCLUDE_DEPTH: usize = 8;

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

pub(super) fn parse_ssh_config_inner(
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
    if key.eq_ignore_ascii_case("host") {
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
        strip_quote_pair(val)
          .split_whitespace()
          .map(str::to_string)
          .collect(),
      ));
      continue;
    }
    if key.eq_ignore_ascii_case("match") {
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
    if key.eq_ignore_ascii_case("include") && !in_match {
      if seen_host && let Some(prev) = cur.take() {
        rule_li.push(prev);
      }
      if depth < MAX_INCLUDE_DEPTH {
        for pat in split_include_pat_li(val) {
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
    let val = strip_quote_pair(val);
    let Some(rule) = cur.as_mut() else {
      continue;
    };
    if key.eq_ignore_ascii_case("hostname") && rule.hostname.is_none() {
      rule.hostname = Some(val.to_string());
    } else if key.eq_ignore_ascii_case("user") && rule.user.is_none() {
      rule.user = Some(val.to_string());
    } else if key.eq_ignore_ascii_case("port") && rule.port.is_none() {
      rule.port = val.parse::<u16>().ok();
    } else if key.eq_ignore_ascii_case("identityfile") {
      rule.identity_li.push(expand_tilde(val));
    } else if key.eq_ignore_ascii_case("proxyjump") && rule.proxy_jump.is_none() {
      let v = if val.eq_ignore_ascii_case("none") {
        String::new()
      } else {
        val.to_string()
      };
      rule.proxy_jump = Some(v);
    } else if key.eq_ignore_ascii_case("stricthostkeychecking") && rule.strict_host_key.is_none() {
      rule.strict_host_key = if val.eq_ignore_ascii_case("no") || val.eq_ignore_ascii_case("off") {
        Some(HostKeyPolicy::Insecure)
      } else if val.eq_ignore_ascii_case("accept-new") {
        Some(HostKeyPolicy::AcceptNew)
      } else if val.eq_ignore_ascii_case("yes") || val.eq_ignore_ascii_case("ask") {
        Some(HostKeyPolicy::Strict)
      } else {
        None
      };
    } else if key.eq_ignore_ascii_case("requesttty") && rule.request_tty.is_none() {
      rule.request_tty = if val.eq_ignore_ascii_case("no") {
        Some(RequestTty::No)
      } else if val.eq_ignore_ascii_case("yes") {
        Some(RequestTty::Yes)
      } else if val.eq_ignore_ascii_case("force") {
        Some(RequestTty::Force)
      } else if val.eq_ignore_ascii_case("auto") {
        Some(RequestTty::Auto)
      } else {
        None
      };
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

fn split_include_pat_li(val: &str) -> Vec<String> {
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
fn strip_quote_pair(s: &str) -> &str {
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

pub(super) fn rule_matches(pattern_li: &[String], host: &str) -> bool {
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
  wildcard_match_inner(pat, text, false)
}

pub(crate) fn wildcard_match_ascii_icase(pat: &str, text: &str) -> bool {
  wildcard_match_inner(pat, text, true)
}

fn wildcard_match_inner(pat: &str, text: &str, ascii_icase: bool) -> bool {
  let p = pat.as_bytes();
  let t = text.as_bytes();
  let (mut pi, mut ti) = (0usize, 0usize);
  let (mut star_p, mut star_t) = (None::<usize>, 0usize);

  while ti < t.len() {
    let ch_eq = pi < p.len()
      && (p[pi] == b'?'
        || if ascii_icase {
          p[pi].eq_ignore_ascii_case(&t[ti])
        } else {
          p[pi] == t[ti]
        });
    if ch_eq {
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
