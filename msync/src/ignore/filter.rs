use std::{
  ffi::OsStr,
  path::{Path as FsPath, PathBuf},
  time::UNIX_EPOCH,
};

use ignore::{
  WalkBuilder,
  gitignore::{Gitignore, GitignoreBuilder},
};
use ihash::{HashMap, HashMapExt};

use crate::{
  Result,
  ignore::{
    IgnoreConfig, ScannedFile, is_reserved_os, is_reserved_rel, rel_path_string,
    resolve_ignore_path,
  },
  model::Path as WillowPath,
};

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

  /// Preloads `.gitignore` matchers on a compute worker so subsequent
  /// [`Self::is_ignored`] calls on Core 0 perform zero filesystem I/O.
  pub fn preload_gitignore(&mut self, subdir: Option<&WillowPath>) {
    let mut gi_map = HashMap::new();
    if !self.cfg.respect_gitignore {
      self.gi_cache = Some(gi_map);
      return;
    }
    load_gi_into_map(&self.root, "", &mut gi_map);
    if let Some(prefix) = subdir
      && !prefix.is_empty()
    {
      let mut cur = self.root.clone();
      let mut rel = String::new();
      for comp in prefix.component_li() {
        cur.push(comp.as_str());
        if !rel.is_empty() {
          rel.push('/');
        }
        rel.push_str(comp.as_str());
        load_gi_into_map(&cur, &rel, &mut gi_map);
      }
    }
    let walk_root = scoped_walk_root(&self.root, subdir);
    if walk_root.exists() {
      let mut builder = WalkBuilder::new(&walk_root);
      builder
        .hidden(false)
        .parents(false)
        .ignore(false)
        .git_global(false)
        .git_exclude(false)
        .require_git(false)
        .git_ignore(false)
        .filter_entry(|e| !is_reserved_os(e.file_name()));
      for item in builder.build().flatten() {
        if item.file_name() == OsStr::new(".gitignore")
          && item.file_type().is_some_and(|ft| ft.is_file())
          && let Some(dir) = item.path().parent()
          && let Ok(rel_dir) = dir.strip_prefix(&self.root)
        {
          let key = rel_path_string(rel_dir).unwrap_or_default();
          gi_map
            .entry(key)
            .or_insert_with(|| Gitignore::new(item.path()).0);
        }
      }
    }
    self.gi_cache = Some(gi_map);
  }

  /// Checks whether a canonical relative path (forward slashes) should be ignored.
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
    if self
      .explicit_matcher
      .matched_path_or_any_parents(&full, is_dir)
      .is_ignore()
    {
      return true;
    }
    if self.cfg.respect_gitignore {
      if let Some(ref gi_map) = self.gi_cache {
        if let Some(gi) = gi_map.get("")
          && gi.matched_path_or_any_parents(&full, is_dir).is_ignore()
        {
          return true;
        }
        let mut prefix = String::new();
        let mut seg_iter = rel.split('/').peekable();
        while let Some(seg) = seg_iter.next() {
          if seg_iter.peek().is_none() {
            break;
          }
          if !prefix.is_empty() {
            prefix.push('/');
          }
          prefix.push_str(seg);
          if let Some(gi) = gi_map.get(&prefix)
            && gi.matched_path_or_any_parents(&full, is_dir).is_ignore()
          {
            return true;
          }
        }
        return false;
      }
      let mut dir = self.root.clone();
      let seg_li: Vec<&str> = rel.split('/').collect();
      for (idx, seg) in seg_li.iter().enumerate() {
        let gi_path = dir.join(".gitignore");
        if gi_path.exists() {
          let (gi, _) = Gitignore::new(&gi_path);
          if gi.matched_path_or_any_parents(&full, is_dir).is_ignore() {
            return true;
          }
        }
        if idx + 1 < seg_li.len() {
          dir.push(seg);
        }
      }
    }
    false
  }

  /// Walks `root` (or `root/<subdir>` when scoped) and returns sorted files.
  pub fn walk(&self, subdir: Option<&WillowPath>) -> Result<Vec<ScannedFile>> {
    let walk_root = scoped_walk_root(&self.root, subdir);
    if !walk_root.exists() {
      return Ok(Vec::new());
    }

    let mut builder = WalkBuilder::new(&walk_root);
    builder
      .hidden(false)
      .parents(false)
      .ignore(false)
      .git_global(false)
      .git_exclude(false)
      .require_git(false)
      .git_ignore(self.cfg.respect_gitignore);

    let custom_name = self
      .cfg
      .ignore_file
      .as_ref()
      .and_then(|p| p.file_name())
      .map(OsStr::to_os_string);

    if let Some(ref ignore_path) = resolve_ignore_path(&self.root, self.cfg.ignore_file.as_deref())
      && ignore_path.exists()
    {
      let _ = builder.add_ignore(ignore_path);
    }

    if self.cfg.respect_gitignore && walk_root != self.root {
      let mut cur = self.root.clone();
      let gi_root = cur.join(".gitignore");
      if gi_root.exists() {
        let _ = builder.add_ignore(gi_root);
      }
      if let Some(prefix) = subdir {
        let comp_li = prefix.component_li();
        for comp in comp_li.iter().take(comp_li.len().saturating_sub(1)) {
          cur.push(comp.as_str());
          let gi_sub = cur.join(".gitignore");
          if gi_sub.exists() {
            let _ = builder.add_ignore(gi_sub);
          }
        }
      }
    }

    let custom_clone = custom_name.clone();
    builder.filter_entry(move |entry| {
      let name = entry.file_name();
      if is_reserved_os(name) {
        return false;
      }
      if let Some(ref custom) = custom_clone
        && name == custom.as_os_str()
      {
        return false;
      }
      true
    });

    let mut out = Vec::new();
    for item in builder.build() {
      let entry = item?;
      let ft = match entry.file_type() {
        Some(ft) => ft,
        None => continue,
      };
      if !ft.is_file() {
        continue;
      }
      let abs_path = entry.path().to_path_buf();
      let Ok(rel) = abs_path.strip_prefix(&self.root) else {
        continue;
      };
      let Some(rel_path) = rel_path_string(rel) else {
        continue;
      };
      if is_reserved_rel(&rel_path) {
        continue;
      }
      if self
        .explicit_matcher
        .matched_path_or_any_parents(&abs_path, false)
        .is_ignore()
      {
        continue;
      }
      let Ok(willow_path) = WillowPath::parse(&rel_path) else {
        continue;
      };
      let meta = entry.metadata()?;
      let mtime_ns = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
      out.push(ScannedFile {
        rel_path,
        willow_path,
        abs_path,
        size: meta.len(),
        mtime_ns,
      });
    }
    out.sort_by(|a, b| a.willow_path.cmp(&b.willow_path));
    Ok(out)
  }
}

fn scoped_walk_root(root: &FsPath, subdir: Option<&WillowPath>) -> PathBuf {
  match subdir {
    Some(prefix) if !prefix.is_empty() => {
      let mut dir = root.to_path_buf();
      for comp in prefix.component_li() {
        dir.push(comp.as_str());
      }
      dir
    }
    _ => root.to_path_buf(),
  }
}

fn load_gi_into_map(dir: &FsPath, key: &str, gi_map: &mut HashMap<String, Gitignore>) {
  let gi_path = dir.join(".gitignore");
  if gi_path.exists() {
    gi_map
      .entry(key.to_owned())
      .or_insert_with(|| Gitignore::new(&gi_path).0);
  }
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
