//! Deterministic, allocation-light `.gitignore` matcher.
//!
//! The matcher implements the git wildmatch subset the sync engine needs:
//! `*`, `?`, character classes, a segment-level `**`, `!` negation, a leading
//! `/` anchor, and a trailing `/` directory restriction. Patterns are compiled
//! once into byte slices, so matching never allocates and never touches a
//! regex engine.

use std::{fs, path::Path as FsPath};

/// Outcome of matching one path against a single ignore file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GiMatch {
  /// No rule matched.
  None,
  /// A rule excluded the path.
  Ignore,
  /// A `!` rule re-included the path.
  Whitelist,
}

/// One compiled `.gitignore` file.
///
/// `base` is the directory that owns the file, relative to the walk root and
/// canonicalized with `/` separators (`""` for the root itself). Rules are
/// applied relative to that directory, exactly like git.
#[derive(Clone, Debug, Default)]
pub struct Gitignore {
  base: String,
  rule_li: Vec<Rule>,
}

#[derive(Clone, Debug)]
struct Rule {
  /// Pattern split on `/`; `**` stays a whole segment.
  seg_li: Vec<Vec<u8>>,
  negated: bool,
  dir_only: bool,
  /// Anchored patterns match the whole base-relative path; otherwise only the
  /// entry name at any depth.
  anchored: bool,
}

impl Gitignore {
  /// Parses `line_li` into a matcher rooted at `base`.
  pub fn from_line_li(base: &str, line_li: &[String]) -> Self {
    let mut rule_li = Vec::with_capacity(line_li.len());
    for line in line_li {
      if let Some(rule) = Rule::parse(line) {
        rule_li.push(rule);
      }
    }
    Self {
      base: base.to_owned(),
      rule_li,
    }
  }

  /// Loads `<base_dir>/.gitignore`, returning `None` when it is absent or
  /// unreadable.
  pub(crate) fn from_dir(base: &str, dir: &FsPath) -> Option<Self> {
    let path = dir.join(".gitignore");
    Self::from_file(base, &path)
  }

  /// Loads one ignore file, returning `None` when it is absent or unreadable.
  pub(crate) fn from_file(base: &str, path: &FsPath) -> Option<Self> {
    let text = fs::read_to_string(path).ok()?;
    let line_li: Vec<String> = text
      .lines()
      .map(str::trim_end)
      .filter(|line| !line.is_empty() && !line.starts_with('#'))
      .map(str::to_owned)
      .collect();
    Some(Self::from_line_li(base, &line_li))
  }

  /// Returns `true` when no rule was compiled.
  pub(crate) fn is_empty(&self) -> bool {
    self.rule_li.is_empty()
  }

  /// Matches a path relative to the walk root.
  ///
  /// Returns [`GiMatch::None`] when the path does not live under the matcher's
  /// base directory.
  pub(crate) fn matched(&self, rel: &str, is_dir: bool) -> GiMatch {
    let Some(sub) = self.strip_base(rel) else {
      return GiMatch::None;
    };
    if sub.is_empty() {
      return GiMatch::None;
    }
    let mut out = GiMatch::None;
    for rule in &self.rule_li {
      if rule.matched(sub, is_dir) {
        out = if rule.negated {
          GiMatch::Whitelist
        } else {
          GiMatch::Ignore
        };
      }
    }
    out
  }

  fn strip_base<'a>(&self, rel: &'a str) -> Option<&'a str> {
    if self.base.is_empty() {
      return Some(rel);
    }
    let rest = rel.strip_prefix(self.base.as_str())?;
    rest.strip_prefix('/')
  }
}

impl Rule {
  fn parse(line: &str) -> Option<Self> {
    let mut text = line.trim_end_matches(' ');
    if text.is_empty() || text.starts_with('#') {
      return None;
    }
    let mut negated = false;
    if let Some(rest) = text.strip_prefix('!') {
      negated = true;
      text = rest;
    } else if let Some(rest) = text.strip_prefix("\\!") {
      text = rest;
    }
    if text.is_empty() {
      return None;
    }
    let mut dir_only = false;
    if let Some(rest) = text.strip_suffix('/') {
      dir_only = true;
      text = rest;
    }
    let mut anchored = false;
    if let Some(rest) = text.strip_prefix('/') {
      anchored = true;
      text = rest;
    }
    if text.is_empty() {
      return None;
    }
    if text.contains('/') {
      anchored = true;
    }
    let mut seg_li = Vec::new();
    for seg in text.split('/') {
      if !seg.is_empty() {
        seg_li.push(seg.as_bytes().to_vec());
      }
    }
    if seg_li.is_empty() {
      return None;
    }
    Some(Self {
      seg_li,
      negated,
      dir_only,
      anchored,
    })
  }

  fn matched(&self, sub: &str, is_dir: bool) -> bool {
    if self.dir_only && !is_dir {
      return false;
    }
    if self.anchored {
      let mut seg_li = Vec::new();
      for seg in sub.split('/') {
        seg_li.push(seg.as_bytes());
      }
      return path_match(&self.seg_li, &seg_li);
    }
    let name = sub.rsplit('/').next().unwrap_or(sub);
    seg_match(&self.seg_li[0], name.as_bytes())
  }
}

/// Matches a pattern split on `/` against a path split on `/`.
///
/// A whole `**` segment matches zero or more path segments; a trailing `**`
/// requires at least one remaining segment, matching everything inside a
/// directory but not the directory itself.
pub fn path_match(pat_li: &[Vec<u8>], text_li: &[&[u8]]) -> bool {
  // A single `**` costs one linear scan. Several `**` segments make the
  // recursive split exponential, so a hostile `.gitignore` such as
  // `**/**/**/x` falls back to a bounded O(m*n) table instead.
  let star_cnt = pat_li.iter().filter(|seg| seg.as_slice() == b"**").count();
  if star_cnt <= 1 {
    path_match_rec(pat_li, text_li)
  } else {
    path_match_dp(pat_li, text_li)
  }
}

fn path_match_rec(pat_li: &[Vec<u8>], text_li: &[&[u8]]) -> bool {
  let mut pi = 0usize;
  let mut ti = 0usize;
  while pi < pat_li.len() {
    if pat_li[pi].as_slice() == b"**" {
      if pi + 1 == pat_li.len() {
        return ti < text_li.len();
      }
      for skip in ti..=text_li.len() {
        if path_match_rec(&pat_li[pi + 1..], &text_li[skip..]) {
          return true;
        }
      }
      return false;
    }
    let Some(seg) = text_li.get(ti) else {
      return false;
    };
    if !seg_match(&pat_li[pi], seg) {
      return false;
    }
    pi += 1;
    ti += 1;
  }
  ti == text_li.len()
}

/// Bottom-up reachability table for patterns with several `**` segments.
fn path_match_dp(pat_li: &[Vec<u8>], text_li: &[&[u8]]) -> bool {
  let m = pat_li.len();
  let n = text_li.len();
  let stride = n + 1;
  let mut dp = vec![false; (m + 1) * stride];
  dp[m * stride + n] = true;
  for pi in (0..m).rev() {
    let star = pat_li[pi].as_slice() == b"**";
    let last_star = star && pi + 1 == m;
    for ti in (0..=n).rev() {
      dp[pi * stride + ti] = if star {
        if last_star {
          ti < n
        } else {
          dp[(pi + 1) * stride + ti] || (ti < n && dp[pi * stride + ti + 1])
        }
      } else {
        ti < n && seg_match(&pat_li[pi], text_li[ti]) && dp[(pi + 1) * stride + ti + 1]
      };
    }
  }
  dp[0]
}

/// Single-segment wildmatch: `*`, `?`, `[...]`, and `\` escapes.
pub fn seg_match(pat: &[u8], text: &[u8]) -> bool {
  let mut pi = 0usize;
  let mut ti = 0usize;
  let mut star: Option<(usize, usize)> = None;
  while ti < text.len() {
    let mut consumed = false;
    if pi < pat.len() {
      match pat[pi] {
        b'*' => {
          star = Some((pi + 1, ti));
          pi += 1;
          continue;
        }
        b'?' => {
          pi += 1;
          ti += 1;
          consumed = true;
        }
        b'[' => match class_match(pat, pi, text[ti]) {
          Some((next, true)) => {
            pi = next;
            ti += 1;
            consumed = true;
          }
          Some((_, false)) => {}
          None => {
            // An unclosed class is a literal `[`, matching git's behaviour.
            if text[ti] == b'[' {
              pi += 1;
              ti += 1;
              consumed = true;
            }
          }
        },
        b'\\' if pi + 1 < pat.len() => {
          if pat[pi + 1] == text[ti] {
            pi += 2;
            ti += 1;
            consumed = true;
          }
        }
        byte => {
          if byte == text[ti] {
            pi += 1;
            ti += 1;
            consumed = true;
          }
        }
      }
    }
    if consumed {
      continue;
    }
    if let Some((sp, st)) = star {
      pi = sp;
      ti = st + 1;
      star = Some((sp, st + 1));
    } else {
      return false;
    }
  }
  while pi < pat.len() && pat[pi] == b'*' {
    pi += 1;
  }
  pi == pat.len()
}

/// Matches one `[...]` class at `open` against `byte`.
///
/// Returns the index just past the class and whether it matched. A class that
/// never closes is treated as a literal `[`.
fn class_match(pat: &[u8], open: usize, byte: u8) -> Option<(usize, bool)> {
  let mut idx = open + 1;
  let mut negated = false;
  if matches!(pat.get(idx), Some(b'!' | b'^')) {
    negated = true;
    idx += 1;
  }
  let mut hit = false;
  let mut first = true;
  while idx < pat.len() {
    let ch = pat[idx];
    if ch == b']' && !first {
      return Some((idx + 1, hit != negated));
    }
    first = false;
    if idx + 2 < pat.len() && pat[idx + 1] == b'-' && pat[idx + 2] != b']' {
      let lo = ch;
      let hi = pat[idx + 2];
      if lo <= byte && byte <= hi {
        hit = true;
      }
      idx += 3;
      continue;
    }
    if ch == byte {
      hit = true;
    }
    idx += 1;
  }
  None
}

/// Matches `rel` against `chain`, returning the decisive rule.
///
/// An excluded ancestor directory wins over any target whitelist, matching
/// git: a file cannot be re-included while one of its parents stays excluded.
pub(crate) fn chain_match(chain: &[Gitignore], rel: &str, is_dir: bool) -> GiMatch {
  let mut start = 0usize;
  let bytes = rel.as_bytes();
  while let Some(off) = bytes[start..].iter().position(|&b| b == b'/') {
    let split = start + off;
    if eval_chain(chain, &rel[..split], true) {
      return GiMatch::Ignore;
    }
    start = split + 1;
  }
  let mut out = GiMatch::None;
  for gi in chain {
    match gi.matched(rel, is_dir) {
      GiMatch::None => {}
      hit => out = hit,
    }
  }
  out
}

/// Walks the ancestor chain for `rel` and reports whether any directory on the
/// way is excluded. A matcher is consulted only for paths under its base.
pub fn chain_ignored(chain: &[Gitignore], rel: &str, is_dir: bool) -> bool {
  chain_ignored_with(rel, is_dir, |path, dir| eval_chain(chain, path, dir))
}

/// Reference-chain variant used when matchers come from the warm cache.
pub fn chain_ignored_ref(chain: &[&Gitignore], rel: &str, is_dir: bool) -> bool {
  chain_ignored_with(rel, is_dir, |path, dir| eval_chain_ref(chain, path, dir))
}

fn chain_ignored_with(rel: &str, is_dir: bool, eval: impl Fn(&str, bool) -> bool) -> bool {
  let mut start = 0usize;
  let bytes = rel.as_bytes();
  while let Some(off) = bytes[start..].iter().position(|&b| b == b'/') {
    let split = start + off;
    if eval(&rel[..split], true) {
      return true;
    }
    start = split + 1;
  }
  eval(rel, is_dir)
}

/// Applies `chain` from root to leaf; the last matching rule wins.
pub fn eval_chain(chain: &[Gitignore], rel: &str, is_dir: bool) -> bool {
  eval_iter(chain.iter(), rel, is_dir)
}

fn eval_chain_ref(chain: &[&Gitignore], rel: &str, is_dir: bool) -> bool {
  eval_iter(chain.iter().copied(), rel, is_dir)
}

fn eval_iter<'a>(chain: impl Iterator<Item = &'a Gitignore>, rel: &str, is_dir: bool) -> bool {
  let mut ignored = false;
  for gi in chain {
    match gi.matched(rel, is_dir) {
      GiMatch::Ignore => ignored = true,
      GiMatch::Whitelist => ignored = false,
      GiMatch::None => {}
    }
  }
  ignored
}
