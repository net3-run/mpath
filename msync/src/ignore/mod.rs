mod filter;
pub(crate) mod glob;

#[cfg(feature = "cli")]
use std::ffi::OsStr;
use std::{
  fs,
  path::{Component, Path as FsPath, PathBuf},
  time::UNIX_EPOCH,
};

pub use filter::IgnoreFilter;
pub(crate) use filter::ScanStreamMsg;

use crate::{Result, model::Path as WillowPath};

/// Hidden state directory inside every sync root (always ignored).
pub const STATE_DIR: &str = ".msync";
/// Default custom ignore filename in the sync root (always ignored).
pub const DEFAULT_IGNORE_FILE: &str = ".msync.ignore";
/// Prefix of atomic staging temporary files (always ignored).
pub const PART_PREFIX: &str = ".msync.part.";
const GIT_DIR: &str = ".git";

/// Configuration controlling `.gitignore` and `.msync.ignore` filtering.
#[derive(Clone, Debug)]
pub struct IgnoreConfig {
  pub respect_gitignore: bool,
  pub ignore_file: Option<PathBuf>,
  pub ignore_rule_li: Vec<String>,
}

impl Default for IgnoreConfig {
  fn default() -> Self {
    Self {
      respect_gitignore: true,
      ignore_file: Some(PathBuf::from(DEFAULT_IGNORE_FILE)),
      ignore_rule_li: Vec::new(),
    }
  }
}

/// Wall-clock nanosecond mtime used as the sync timestamp (`0` when the
/// platform cannot report it), shared by the walker and catalog validation.
#[must_use]
pub fn metadata_mtime_ns(meta: &fs::Metadata) -> u64 {
  meta
    .modified()
    .ok()
    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
    .map_or(0, |dur| u64::try_from(dur.as_nanos()).unwrap_or(u64::MAX))
}

/// One non-ignored regular file discovered during a directory walk.
#[derive(Clone, Debug)]
pub struct ScannedFile {
  pub rel_path: String,
  pub willow_path: WillowPath,
  pub abs_path: PathBuf,
  pub size: u64,
  pub mtime_ns: u64,
}

/// Returns `true` if a path component belongs to internal sync or git metadata.
#[must_use]
pub fn is_reserved_name(name: &str) -> bool {
  name.eq_ignore_ascii_case(STATE_DIR)
    || name.eq_ignore_ascii_case(DEFAULT_IGNORE_FILE)
    || name.eq_ignore_ascii_case(GIT_DIR)
    || (name.len() >= PART_PREFIX.len()
      && name.as_bytes()[..PART_PREFIX.len()].eq_ignore_ascii_case(PART_PREFIX.as_bytes()))
}

/// Returns `true` if any component of a relative path is reserved.
#[must_use]
pub fn is_reserved_rel(rel: &str) -> bool {
  rel.split('/').any(is_reserved_name)
}

#[cfg(feature = "cli")]
pub(crate) fn is_reserved_os(name: &OsStr) -> bool {
  name.to_str().is_some_and(is_reserved_name)
}

/// Resolves the custom ignore file path relative to `root`.
#[must_use]
pub fn resolve_ignore_path(root: &FsPath, ignore_file: Option<&FsPath>) -> Option<PathBuf> {
  let file = ignore_file?;
  if file.is_absolute() {
    Some(file.to_path_buf())
  } else {
    Some(root.join(file))
  }
}

/// Loads non-empty, non-comment rule lines from the configured ignore file
/// (defaults to `.msync.ignore` when `ignore_file` is `None`).
pub fn load_ignore_rule_li(root: &FsPath, ignore_file: Option<&FsPath>) -> Result<Vec<String>> {
  let target = ignore_file.unwrap_or_else(|| FsPath::new(DEFAULT_IGNORE_FILE));
  let Some(path) = resolve_ignore_path(root, Some(target)) else {
    return Ok(Vec::new());
  };
  if !path.exists() {
    return Ok(Vec::new());
  }
  let text = fs::read_to_string(path)?;
  let rule_li = text
    .lines()
    .map(str::trim)
    .filter(|line| !line.is_empty() && !line.starts_with('#'))
    .map(str::to_owned)
    .collect();
  Ok(rule_li)
}

/// Persists `rule_li` into the configured ignore file (defaults to
/// `.msync.ignore` when `ignore_file` is `None`).
pub fn save_ignore_rule_li(
  root: &FsPath,
  ignore_file: Option<&FsPath>,
  rule_li: &[String],
) -> Result<()> {
  let target = ignore_file.unwrap_or_else(|| FsPath::new(DEFAULT_IGNORE_FILE));
  let Some(path) = resolve_ignore_path(root, Some(target)) else {
    return Ok(());
  };
  if let Some(parent) = path.parent() {
    fs::create_dir_all(parent)?;
  }
  let mut content = String::new();
  for rule in rule_li {
    content.push_str(rule);
    content.push('\n');
  }
  fs::write(path, content)?;
  Ok(())
}

/// Converts a filesystem path relative to `root` into a canonical `/` string.
#[must_use]
pub fn rel_path_string(rel: &FsPath) -> Option<String> {
  let mut out = String::new();
  for comp in rel.components() {
    let Component::Normal(seg) = comp else {
      return None;
    };
    let text = seg.to_str()?;
    if !out.is_empty() {
      out.push('/');
    }
    out.push_str(text);
  }
  if out.is_empty() { None } else { Some(out) }
}
