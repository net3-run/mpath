//! Entry filtering, directory listing and subtree walking.

use super::*;

type DirScan = (Vec<OsString>, Vec<ChildDir>);

impl IgnoreFilter {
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
    if let Some(name) = self.custom_name()
      && rel.split('/').any(|seg| seg == name)
    {
      return true;
    }

    if !self.explicit_matcher.is_empty() {
      match chain_match(slice::from_ref(&self.explicit_matcher), rel, is_dir) {
        GiMatch::Ignore => return true,
        GiMatch::Whitelist => return false,
        GiMatch::None => {}
      }
    }

    if self.cfg.respect_gitignore {
      return self.is_ignored_by_gitignore(rel, is_dir);
    }
    false
  }

  pub(super) fn custom_name(&self) -> Option<&str> {
    self
      .cfg
      .ignore_file
      .as_ref()
      .and_then(|p| p.file_name())
      .and_then(OsStr::to_str)
  }

  pub(super) fn is_ignored_by_gitignore(&self, rel: &str, is_dir: bool) -> bool {
    let parent = rel.rsplit_once('/').map_or("", |(head, _)| head);
    if let Some(ref gi_map) = self.gi_cache {
      let mut chain: Vec<&Gitignore> = Vec::with_capacity(4);
      if let Some(gi) = gi_map.get("") {
        chain.push(gi);
      }
      let mut prefix = String::new();
      for seg in parent.split('/').filter(|seg| !seg.is_empty()) {
        if !prefix.is_empty() {
          prefix.push('/');
        }
        prefix.push_str(seg);
        if let Some(gi) = gi_map.get(&prefix) {
          chain.push(gi);
        }
      }
      return chain_ignored_ref(&chain, rel, is_dir);
    }

    let mut chain: Vec<Gitignore> = Vec::new();
    if let Some(gi) = Gitignore::from_dir("", &self.root) {
      chain.push(gi);
    }
    let mut dir = self.root.clone();
    let mut prefix = String::new();
    for seg in parent.split('/').filter(|seg| !seg.is_empty()) {
      dir.push(seg);
      if !prefix.is_empty() {
        prefix.push('/');
      }
      prefix.push_str(seg);
      if let Some(gi) = Gitignore::from_dir(&prefix, &dir) {
        chain.push(gi);
      }
    }
    chain_ignored(&chain, rel, is_dir)
  }

  pub(super) fn preload_ancestor_gi(
    &self,
    subdir: Option<&WillowPath>,
  ) -> Vec<(String, Gitignore)> {
    let mut out = Vec::new();
    if !self.cfg.respect_gitignore {
      return out;
    }
    if let Some(gi) = Gitignore::from_dir("", &self.root) {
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
        if let Some(gi) = Gitignore::from_dir(&rel, &cur) {
          out.push((rel.clone(), gi));
        }
      }
    }
    out
  }

  /// Returns the filter used to prune one directory entry.
  pub(super) fn entry_ignored(&self, chain: &[Gitignore], rel: &str, is_dir: bool) -> bool {
    if is_reserved_rel(rel) {
      return true;
    }
    if let Some(name) = self.custom_name()
      && rel.split('/').any(|seg| seg == name)
    {
      return true;
    }
    if !self.explicit_matcher.is_empty() {
      match chain_match(slice::from_ref(&self.explicit_matcher), rel, is_dir) {
        GiMatch::Ignore => return true,
        GiMatch::Whitelist => return false,
        GiMatch::None => {}
      }
    }
    self.cfg.respect_gitignore && chain_match(chain, rel, is_dir) == GiMatch::Ignore
  }

  pub(super) fn send_err(tx: &MTx<mpsc::Ring<ScanStreamMsg>>, err: IoError) {
    let _ = tx.send(ScanStreamMsg::Err(err.into()));
  }

  /// Lists `dir`, returning eligible files and non-pruned child directories.
  pub(super) fn list_dir(
    &self,
    chain: &[Gitignore],
    dir: &FsPath,
    rel: &str,
    tx: &MTx<mpsc::Ring<ScanStreamMsg>>,
  ) -> Option<DirScan> {
    let iter = match fs::read_dir(dir) {
      Ok(iter) => iter,
      Err(err) => {
        Self::send_err(tx, err);
        return None;
      }
    };
    let mut file_li = Vec::new();
    let mut child_li = Vec::new();
    for entry in iter {
      let entry = match entry {
        Ok(entry) => entry,
        Err(err) => {
          Self::send_err(tx, err);
          continue;
        }
      };
      let name = entry.file_name();
      let Some(name) = name.to_str() else {
        continue;
      };
      let Ok(file_type) = entry.file_type() else {
        continue;
      };
      if file_type.is_symlink() {
        continue;
      }
      let child_rel = join_rel(rel, name);
      let is_dir = file_type.is_dir();
      if self.entry_ignored(chain, &child_rel, is_dir) {
        continue;
      }
      if is_dir {
        child_li.push(ChildDir {
          dir: entry.path(),
          rel: child_rel,
        });
      } else if file_type.is_file() {
        file_li.push(entry.file_name());
      }
    }
    Some((file_li, child_li))
  }

  pub(super) fn build_file(
    &self,
    dir: &FsPath,
    rel_dir: &str,
    name: &OsStr,
    tx: &MTx<mpsc::Ring<ScanStreamMsg>>,
  ) -> Option<ScannedFile> {
    let name = name.to_str()?;
    self.scanned_file(dir.join(name), join_rel(rel_dir, name), tx)
  }

  pub(super) fn scanned_file(
    &self,
    abs_path: PathBuf,
    rel_path: String,
    tx: &MTx<mpsc::Ring<ScanStreamMsg>>,
  ) -> Option<ScannedFile> {
    let meta = match fs::symlink_metadata(&abs_path) {
      Ok(meta) => meta,
      Err(err) => {
        Self::send_err(tx, err);
        return None;
      }
    };
    if !meta.is_file() {
      return None;
    }
    let willow_path = WillowPath::parse(&rel_path).ok()?;
    Some(ScannedFile {
      rel_path,
      willow_path,
      abs_path,
      size: meta.len(),
      mtime_ns: metadata_mtime_ns(&meta),
    })
  }

  /// Splits subtrees until `target` units exist or no unit has two subdirs.
  ///
  /// Files directly inside a split unit are emitted here, so every path is
  /// visited exactly once and each directory belongs to one worker.
  pub(super) fn split_units(
    &self,
    unit_li: &mut Vec<WalkUnit>,
    checked: &mut Vec<bool>,
    target: usize,
    tx: &MTx<mpsc::Ring<ScanStreamMsg>>,
  ) {
    let mut batch = Batch::new(tx);
    while unit_li.len() < target {
      let Some(idx) = checked.iter().position(|done| !done) else {
        break;
      };
      checked[idx] = true;
      let Some((file_li, child_li)) = self.list_dir(
        &unit_li[idx].chain,
        &unit_li[idx].dir,
        &unit_li[idx].rel,
        tx,
      ) else {
        continue;
      };
      if child_li.len() < 2 {
        continue;
      }
      let unit = unit_li.swap_remove(idx);
      checked.swap_remove(idx);
      for name in file_li {
        if let Some(file) = self.build_file(&unit.dir, &unit.rel, &name, tx)
          && !batch.push(file)
        {
          return;
        }
      }
      if !batch.flush() {
        return;
      }
      for child in child_li {
        let mut chain = unit.chain.clone();
        if self.cfg.respect_gitignore
          && let Some(gi) = Gitignore::from_dir(&child.rel, &child.dir)
        {
          if tx
            .send(ScanStreamMsg::Gitignore {
              rel_dir: child.rel.clone(),
              gi: gi.clone(),
            })
            .is_err()
          {
            return;
          }
          chain.push(gi);
        }
        unit_li.push(WalkUnit {
          dir: child.dir,
          rel: child.rel,
          chain,
        });
        checked.push(false);
      }
    }
  }

  /// Walks one subtree, streaming file batches and nested ignore files.
  pub(super) fn walk_unit(&self, unit: WalkUnit, tx: &MTx<mpsc::Ring<ScanStreamMsg>>) -> bool {
    let mut chain = unit.chain;
    let mut batch = Batch::new(tx);
    let mut stack = vec![WalkTask::Enter {
      dir: unit.dir,
      rel: unit.rel,
      load_self: false,
    }];
    while let Some(task) = stack.pop() {
      match task {
        WalkTask::Leave(pushed) => {
          if pushed {
            chain.pop();
          }
        }
        WalkTask::Enter {
          dir,
          rel,
          load_self,
        } => {
          let pushed = if load_self && self.cfg.respect_gitignore {
            match Gitignore::from_dir(&rel, &dir) {
              Some(gi) => {
                if tx
                  .send(ScanStreamMsg::Gitignore {
                    rel_dir: rel.clone(),
                    gi: gi.clone(),
                  })
                  .is_err()
                {
                  return false;
                }
                chain.push(gi);
                true
              }
              None => false,
            }
          } else {
            false
          };
          stack.push(WalkTask::Leave(pushed));
          let Some((file_li, child_li)) = self.list_dir(&chain, &dir, &rel, tx) else {
            continue;
          };
          for name in file_li {
            if let Some(file) = self.build_file(&dir, &rel, &name, tx)
              && !batch.push(file)
            {
              return false;
            }
          }
          for child in child_li.into_iter().rev() {
            stack.push(WalkTask::Enter {
              dir: child.dir,
              rel: child.rel,
              load_self: true,
            });
          }
        }
      }
    }
    batch.flush()
  }
}
