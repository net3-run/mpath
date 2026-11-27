use std::{
  ffi::OsStr,
  io::Error as IoError,
  mem,
  path::{Path as FsPath, PathBuf},
  result,
  thread::scope,
  time::UNIX_EPOCH,
};

use ignore::{
  DirEntry, Match, ParallelVisitor, ParallelVisitorBuilder, WalkBuilder, WalkState,
  gitignore::{Gitignore, GitignoreBuilder},
};
use ihash::{HashMap, HashMapExt};
use qio::chan::{MTx, mpsc};

use crate::{
  Error, Result,
  ignore::{
    IgnoreConfig, ScannedFile, is_reserved_os, is_reserved_rel, rel_path_string,
    resolve_ignore_path,
  },
  model::Path as WillowPath,
};

const WALK_BATCH_LEN: usize = 64;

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

impl IgnoreFilter {
  /// Builds an ignore filter rooted at `root`.
  pub fn new(root: &FsPath, cfg: IgnoreConfig) -> Result<Self> {
    let explicit_matcher = build_explicit_matcher(root, &cfg)?;
    Ok(Self {
      root: root.to_path_buf(),
      cfg,
      explicit_matcher,
      gi_cache: None,
    })
  }

  /// Stores the `.gitignore` cache populated during parallel traversal.
  pub(crate) fn set_gi_cache(&mut self, gi_cache: HashMap<String, Gitignore>) {
    self.gi_cache = Some(gi_cache);
  }

  /// Checks whether a canonical relative path (forward slashes) should be ignored,
  /// honoring parent directory pruning and nested `.gitignore` `!negation` precedence.
  #[must_use]
  pub fn is_ignored(&self, rel: &str, is_dir: bool) -> bool {
    if is_reserved_rel(rel) {
      return true;
    }
    if let Some(name) = self
      .cfg
      .ignore_file
      .as_ref()
      .and_then(|p| p.file_name())
      .and_then(OsStr::to_str)
      && rel.split('/').any(|seg| seg == name)
    {
      return true;
    }

    let full = self.root.join(rel);
    if !self.explicit_matcher.is_empty() {
      let mut anc = self.root.clone();
      let mut iter = rel.split('/').peekable();
      while let Some(seg) = iter.next() {
        if iter.peek().is_none() {
          break;
        }
        anc.push(seg);
        if self.explicit_matcher.matched(&anc, true).is_ignore() {
          return true;
        }
      }
      match self.explicit_matcher.matched(&full, is_dir) {
        Match::Ignore(_) => return true,
        Match::Whitelist(_) => return false,
        Match::None => {}
      }
    }

    if self.cfg.respect_gitignore {
      return self.is_ignored_by_gitignore(rel, &full, is_dir);
    }
    false
  }

  fn is_ignored_by_gitignore(&self, rel: &str, full: &FsPath, is_dir: bool) -> bool {
    let seg_li: Vec<&str> = rel.split('/').collect();
    if seg_li.is_empty() {
      return false;
    }
    if let Some(ref gi_map) = self.gi_cache {
      let mut chain: Vec<Option<&Gitignore>> = Vec::with_capacity(seg_li.len());
      chain.push(gi_map.get(""));
      let mut prefix = String::new();
      for seg in &seg_li[..seg_li.len() - 1] {
        if !prefix.is_empty() {
          prefix.push('/');
        }
        prefix.push_str(seg);
        chain.push(gi_map.get(&prefix));
      }
      return check_ancestors_and_target(&self.root, &seg_li, &chain, full, is_dir);
    }

    let mut owned_chain: Vec<Option<Gitignore>> = Vec::with_capacity(seg_li.len());
    let mut dir = self.root.clone();
    owned_chain.push(load_gi(&dir));
    for seg in &seg_li[..seg_li.len() - 1] {
      dir.push(seg);
      owned_chain.push(load_gi(&dir));
    }
    let ref_chain: Vec<Option<&Gitignore>> = owned_chain.iter().map(|opt| opt.as_ref()).collect();
    check_ancestors_and_target(&self.root, &seg_li, &ref_chain, full, is_dir)
  }

  fn preload_ancestor_gi(&self, subdir: Option<&WillowPath>) -> Vec<(String, Gitignore)> {
    let mut out = Vec::new();
    if !self.cfg.respect_gitignore {
      return out;
    }
    if let Some(gi) = load_gi(&self.root) {
      out.push((String::new(), gi));
    }
    if let Some(prefix) = subdir
      && !prefix.is_empty()
    {
      let mut cur = self.root.clone();
      let mut rel = String::new();
      for comp in prefix.component_iter() {
        cur.push(comp);
        if !rel.is_empty() {
          rel.push('/');
        }
        rel.push_str(comp);
        if let Some(gi) = load_gi(&cur) {
          out.push((rel.clone(), gi));
        }
      }
    }
    out
  }

  fn build_walk_builder(&self, walk_root: &FsPath, subdir: Option<&WillowPath>) -> WalkBuilder {
    let mut builder = WalkBuilder::new(walk_root);
    builder
      .hidden(false)
      .parents(false)
      .ignore(false)
      .git_global(false)
      .git_exclude(false)
      .require_git(false)
      .git_ignore(self.cfg.respect_gitignore);

    if self.cfg.respect_gitignore && walk_root != self.root {
      let mut cur = self.root.clone();
      let gi_root = cur.join(".gitignore");
      if gi_root.exists() {
        let _ = builder.add_ignore(gi_root);
      }
      if let Some(prefix) = subdir {
        let mut iter = prefix.component_iter().peekable();
        while let Some(comp) = iter.next() {
          if iter.peek().is_none() {
            break;
          }
          cur.push(comp);
          let gi_sub = cur.join(".gitignore");
          if gi_sub.exists() {
            let _ = builder.add_ignore(gi_sub);
          }
        }
      }
    }

    let custom_name = self
      .cfg
      .ignore_file
      .as_ref()
      .and_then(|p| p.file_name())
      .map(OsStr::to_os_string);
    let explicit = self.explicit_matcher.clone();
    builder.filter_entry(move |entry| {
      if entry.depth() == 0 {
        return true;
      }
      let name = entry.file_name();
      if is_reserved_os(name) {
        return false;
      }
      if let Some(ref custom) = custom_name
        && name == custom.as_os_str()
      {
        return false;
      }
      let is_dir = entry.file_type().is_some_and(|ft| ft.is_dir());
      !explicit.matched(entry.path(), is_dir).is_ignore()
    });
    builder
  }

  /// Runs a parallel directory walk streaming discovered files and `.gitignore`
  /// matchers over `tx` as soon as each 64-entry batch is ready.
  pub(crate) fn stream_walk_parallel(
    &self,
    subdir: Option<&WillowPath>,
    threads: usize,
    tx: MTx<mpsc::Ring<ScanStreamMsg>>,
  ) {
    for (rel_dir, gi) in self.preload_ancestor_gi(subdir) {
      if tx.send(ScanStreamMsg::Gitignore { rel_dir, gi }).is_err() {
        return;
      }
    }
    let walk_root = scoped_walk_root(&self.root, subdir);
    if !walk_root.exists() {
      let _ = tx.send(ScanStreamMsg::Done);
      return;
    }

    let mut builder = self.build_walk_builder(&walk_root, subdir);
    if threads > 0 {
      builder.threads(threads);
    }
    let mut visitor_builder = StreamVisitorBuilder {
      root: self.root.clone(),
      respect_gitignore: self.cfg.respect_gitignore,
      tx: tx.clone(),
    };
    builder.build_parallel().visit(&mut visitor_builder);
    let _ = tx.send(ScanStreamMsg::Done);
  }

  /// Walks `root` (or `root/<subdir>`) in parallel, returning sorted files while
  /// loading every encountered `.gitignore` matcher so [`Self::is_ignored`] needs
  /// zero filesystem I/O.
  pub fn scan(&mut self, subdir: Option<&WillowPath>) -> Result<Vec<ScannedFile>> {
    let mut gi_map = HashMap::new();
    let walk_root = scoped_walk_root(&self.root, subdir);
    if !walk_root.exists() {
      for (rel_dir, gi) in self.preload_ancestor_gi(subdir) {
        gi_map.entry(rel_dir).or_insert(gi);
      }
      self.gi_cache = Some(gi_map);
      return Ok(Vec::new());
    }

    let (tx, rx) = mpsc::bounded_block::<ScanStreamMsg>(256);
    let filter_ref = &*self;
    let mut out = Vec::new();
    let mut first_err: Option<Error> = None;
    scope(|s| {
      s.spawn(move || {
        filter_ref.stream_walk_parallel(subdir, 0, tx);
      });
      while let Ok(msg) = rx.recv() {
        match msg {
          ScanStreamMsg::FileBatch(batch) => out.extend(batch),
          ScanStreamMsg::Gitignore { rel_dir, gi } => {
            gi_map.entry(rel_dir).or_insert(gi);
          }
          ScanStreamMsg::Err(err) if first_err.is_none() => first_err = Some(err),
          ScanStreamMsg::Err(_) => {}
          ScanStreamMsg::Done => break,
        }
      }
    });
    if let Some(err) = first_err {
      return Err(err);
    }
    out.sort_by(|a, b| a.willow_path.cmp(&b.willow_path));
    self.gi_cache = Some(gi_map);
    Ok(out)
  }
}

struct StreamVisitorBuilder {
  root: PathBuf,
  respect_gitignore: bool,
  tx: MTx<mpsc::Ring<ScanStreamMsg>>,
}

impl<'s> ParallelVisitorBuilder<'s> for StreamVisitorBuilder {
  fn build(&mut self) -> Box<dyn ParallelVisitor + 's> {
    Box::new(StreamVisitor {
      root: self.root.clone(),
      respect_gitignore: self.respect_gitignore,
      tx: self.tx.clone(),
      batch: Vec::with_capacity(WALK_BATCH_LEN),
    })
  }
}

struct StreamVisitor {
  root: PathBuf,
  respect_gitignore: bool,
  tx: MTx<mpsc::Ring<ScanStreamMsg>>,
  batch: Vec<ScannedFile>,
}

impl StreamVisitor {
  fn flush_batch(&mut self) -> WalkState {
    if self.batch.is_empty() {
      return WalkState::Continue;
    }
    let batch = mem::replace(&mut self.batch, Vec::with_capacity(WALK_BATCH_LEN));
    if self.tx.send(ScanStreamMsg::FileBatch(batch)).is_err() {
      WalkState::Quit
    } else {
      WalkState::Continue
    }
  }

  fn push_entry(&mut self, entry: DirEntry) -> WalkState {
    let Some(ft) = entry.file_type() else {
      return WalkState::Continue;
    };
    if !ft.is_file() {
      return WalkState::Continue;
    }
    if self.respect_gitignore
      && entry.file_name() == OsStr::new(".gitignore")
      && let Some(dir) = entry.path().parent()
      && let Ok(rel_dir) = dir.strip_prefix(&self.root)
    {
      let key = rel_path_string(rel_dir).unwrap_or_default();
      let gi = Gitignore::new(entry.path()).0;
      if self
        .tx
        .send(ScanStreamMsg::Gitignore { rel_dir: key, gi })
        .is_err()
      {
        return WalkState::Quit;
      }
    }
    let abs_path = entry.path().to_path_buf();
    let Ok(rel) = abs_path.strip_prefix(&self.root) else {
      return WalkState::Continue;
    };
    let Some(rel_path) = rel_path_string(rel) else {
      return WalkState::Continue;
    };
    if is_reserved_rel(&rel_path) {
      return WalkState::Continue;
    }
    let Ok(willow_path) = WillowPath::parse(&rel_path) else {
      return WalkState::Continue;
    };
    let meta = match entry.metadata() {
      Ok(meta) => meta,
      Err(err) => {
        let _ = self.tx.send(ScanStreamMsg::Err(IoError::other(err).into()));
        return WalkState::Continue;
      }
    };
    let mtime_ns = meta
      .modified()
      .ok()
      .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
      .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
    self.batch.push(ScannedFile {
      rel_path,
      willow_path,
      abs_path,
      size: meta.len(),
      mtime_ns,
    });
    if self.batch.len() >= WALK_BATCH_LEN {
      self.flush_batch()
    } else {
      WalkState::Continue
    }
  }
}

impl ParallelVisitor for StreamVisitor {
  fn visit(&mut self, item: result::Result<DirEntry, ignore::Error>) -> WalkState {
    match item {
      Ok(entry) => self.push_entry(entry),
      Err(err) => {
        if self
          .tx
          .send(ScanStreamMsg::Err(IoError::other(err).into()))
          .is_err()
        {
          WalkState::Quit
        } else {
          WalkState::Continue
        }
      }
    }
  }
}

impl Drop for StreamVisitor {
  fn drop(&mut self) {
    let _ = self.flush_batch();
  }
}

fn eval_gi_chain(chain: &[Option<&Gitignore>], path: &FsPath, is_dir: bool) -> bool {
  let mut ignored = false;
  for gi in chain.iter().flatten() {
    match gi.matched(path, is_dir) {
      Match::Ignore(_) => ignored = true,
      Match::Whitelist(_) => ignored = false,
      Match::None => {}
    }
  }
  ignored
}

fn check_ancestors_and_target(
  root: &FsPath,
  seg_li: &[&str],
  chain: &[Option<&Gitignore>],
  full: &FsPath,
  is_dir: bool,
) -> bool {
  let mut anc = root.to_path_buf();
  for (idx, seg) in seg_li[..seg_li.len() - 1].iter().enumerate() {
    anc.push(seg);
    if eval_gi_chain(&chain[..=idx], &anc, true) {
      return true;
    }
  }
  eval_gi_chain(chain, full, is_dir)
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

fn load_gi(dir: &FsPath) -> Option<Gitignore> {
  let gi_path = dir.join(".gitignore");
  gi_path.exists().then(|| Gitignore::new(&gi_path).0)
}

fn build_explicit_matcher(root: &FsPath, cfg: &IgnoreConfig) -> Result<Gitignore> {
  let mut builder = GitignoreBuilder::new(root);
  if let Some(ignore_path) = resolve_ignore_path(root, cfg.ignore_file.as_deref())
    && ignore_path.exists()
    && let Some(err) = builder.add(ignore_path)
  {
    return Err(err.into());
  }
  for rule in &cfg.ignore_rule_li {
    builder.add_line(None, rule)?;
  }
  Ok(builder.build()?)
}
