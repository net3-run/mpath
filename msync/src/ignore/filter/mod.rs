//! Parallel streaming directory walk with `.gitignore` + `.msync.ignore`
//! filtering.
//!
//! The matcher is a zero-regex FSM (see [`super::glob`]); the walker partitions
//! the tree into disjoint subtrees so several OS threads can stream batches
//! without a shared lock, and every discovered `.gitignore` is forwarded to the
//! session so later path checks need no filesystem I/O.

use std::{
  ffi::{OsStr, OsString},
  fs,
  io::{Error as IoError, ErrorKind},
  mem,
  path::{Path as FsPath, PathBuf},
  slice, thread,
};

use hio::chan::{MTx, mpsc};
use ihash::HashMap;
#[cfg(feature = "cli")]
use ihash::HashMapExt;

use super::glob::{GiMatch, Gitignore, chain_ignored, chain_ignored_ref, chain_match};
use crate::{
  Error, Result,
  ignore::{
    IgnoreConfig, ScannedFile, is_reserved_rel, metadata_mtime_ns, rel_path_string,
    resolve_ignore_path,
  },
  model::Path as WillowPath,
  space::rel_to_fs_path,
};

const WALK_BATCH_LEN: usize = 64;
/// Upper bound on walker threads; beyond this directory metadata saturates.
const MAX_WALK_THREAD: usize = 32;

/// Streaming messages emitted by [`IgnoreFilter::stream_walk_parallel`].
pub(crate) enum ScanStreamMsg {
  FileBatch(Vec<ScannedFile>),
  Gitignore { rel_dir: String, gi: Gitignore },
  Err(Error),
  Done,
}

/// Combined `.gitignore` + `.msync.ignore` + built-in path filter.
#[derive(Clone, Debug)]
pub struct IgnoreFilter {
  root: PathBuf,
  cfg: IgnoreConfig,
  explicit_matcher: Gitignore,
  gi_cache: Option<HashMap<String, Gitignore>>,
}

/// One disjoint subtree handed to a single walker thread.
struct WalkUnit {
  dir: PathBuf,
  rel: String,
  /// Matchers from the walk root through `dir` itself.
  chain: Vec<Gitignore>,
}

/// A subdirectory discovered while listing a directory.
struct ChildDir {
  dir: PathBuf,
  rel: String,
}

/// A walker task: enter a directory (optionally loading its `.gitignore`) or
/// leave it and drop the matcher pushed by [`WalkTask::Enter`].
enum WalkTask {
  Enter {
    dir: PathBuf,
    rel: String,
    load_self: bool,
  },
  Leave(bool),
}

/// Batches discovered files to cut channel traffic to one send per 64 entries.
struct Batch<'a> {
  tx: &'a MTx<mpsc::Ring<ScanStreamMsg>>,
  buf: Vec<ScannedFile>,
}

impl<'a> Batch<'a> {
  fn new(tx: &'a MTx<mpsc::Ring<ScanStreamMsg>>) -> Self {
    Self {
      tx,
      buf: Vec::with_capacity(WALK_BATCH_LEN),
    }
  }

  fn push(&mut self, file: ScannedFile) -> bool {
    self.buf.push(file);
    if self.buf.len() >= WALK_BATCH_LEN {
      self.flush()
    } else {
      true
    }
  }

  fn flush(&mut self) -> bool {
    if self.buf.is_empty() {
      return true;
    }
    let batch = mem::replace(&mut self.buf, Vec::with_capacity(WALK_BATCH_LEN));
    self.tx.send(ScanStreamMsg::FileBatch(batch)).is_ok()
  }
}

impl Drop for Batch<'_> {
  fn drop(&mut self) {
    let _ = self.flush();
  }
}

fn join_rel(rel_dir: &str, name: &str) -> String {
  if rel_dir.is_empty() {
    name.to_owned()
  } else {
    let mut out = String::with_capacity(rel_dir.len() + 1 + name.len());
    out.push_str(rel_dir);
    out.push('/');
    out.push_str(name);
    out
  }
}

fn scoped_walk_root(root: &FsPath, subdir: Option<&WillowPath>) -> PathBuf {
  match subdir {
    Some(prefix) if !prefix.is_empty() => {
      let mut dir = root.to_path_buf();
      for comp in prefix.component_iter() {
        dir.push(comp);
      }
      dir
    }
    _ => root.to_path_buf(),
  }
}

fn build_explicit_matcher(root: &FsPath, cfg: &IgnoreConfig) -> Result<Gitignore> {
  let mut line_li = Vec::new();
  if let Some(ignore_path) = resolve_ignore_path(root, cfg.ignore_file.as_deref())
    && ignore_path.exists()
  {
    let text = fs::read_to_string(&ignore_path)?;
    line_li.extend(text.lines().map(str::to_owned));
  }
  line_li.extend(cfg.ignore_rule_li.iter().cloned());
  Ok(Gitignore::from_line_li("", &line_li))
}

mod scan;
mod walk;
