//! Parallel walk entry points and result batching.

use super::*;

impl IgnoreFilter {
  /// Runs a parallel directory walk streaming discovered files and `.gitignore`
  /// matchers over `tx` as soon as each 64-entry batch is ready.
  pub(crate) fn stream_walk_parallel(
    &self,
    subdir: Option<&WillowPath>,
    threads: usize,
    tx: MTx<mpsc::Ring<ScanStreamMsg>>,
  ) {
    let has_subdir = subdir.is_some_and(|sub| !sub.is_empty());
    if let Some(sub) = subdir
      && !sub.is_empty()
    {
      match rel_to_fs_path(&self.root, sub.as_rel()) {
        Ok(_) => {}
        Err(Error::Io(err)) if err.kind() == ErrorKind::NotFound => {
          let _ = tx.send(ScanStreamMsg::Done);
          return;
        }
        Err(err) => {
          let _ = tx.send(ScanStreamMsg::Err(err));
          let _ = tx.send(ScanStreamMsg::Done);
          return;
        }
      }
    }
    let mut chain = Vec::new();
    for (rel_dir, gi) in self.preload_ancestor_gi(subdir) {
      if tx
        .send(ScanStreamMsg::Gitignore {
          rel_dir,
          gi: gi.clone(),
        })
        .is_err()
      {
        return;
      }
      chain.push(gi);
    }
    let walk_root = scoped_walk_root(&self.root, subdir);
    let root_meta = if has_subdir {
      fs::symlink_metadata(&walk_root)
    } else {
      fs::metadata(&walk_root)
    };
    let root_meta = match root_meta {
      Ok(meta) => meta,
      Err(err) => {
        if err.kind() != ErrorKind::NotFound {
          Self::send_err(&tx, err);
        }
        let _ = tx.send(ScanStreamMsg::Done);
        return;
      }
    };
    let start_rel = walk_root
      .strip_prefix(&self.root)
      .ok()
      .and_then(rel_path_string)
      .unwrap_or_default();
    // A single-file root (push of one file) is not a directory: emit just it.
    if root_meta.is_file() {
      if !self.entry_ignored(&chain, &start_rel, false)
        && let Ok(willow_path) = WillowPath::parse(&start_rel)
      {
        let file = ScannedFile {
          rel_path: start_rel,
          willow_path,
          abs_path: walk_root,
          size: root_meta.len(),
          mtime_ns: metadata_mtime_ns(&root_meta),
        };
        let mut batch = Batch::new(&tx);
        if batch.push(file) {
          batch.flush();
        }
      }
      let _ = tx.send(ScanStreamMsg::Done);
      return;
    }
    if !root_meta.is_dir() {
      let _ = tx.send(ScanStreamMsg::Done);
      return;
    }

    let worker_cnt = if threads == 0 {
      thread::available_parallelism().map_or(1, |n| n.get())
    } else {
      threads
    }
    .clamp(1, MAX_WALK_THREAD);

    let mut unit_li = vec![WalkUnit {
      dir: walk_root,
      rel: start_rel,
      chain,
    }];
    let mut checked = vec![false];
    self.split_units(&mut unit_li, &mut checked, worker_cnt, &tx);

    if worker_cnt == 1 || unit_li.len() == 1 {
      for unit in unit_li {
        if !self.walk_unit(unit, &tx) {
          return;
        }
      }
    } else {
      let mut bucket_li: Vec<Vec<WalkUnit>> = (0..unit_li.len().min(worker_cnt))
        .map(|_| Vec::new())
        .collect();
      let bucket_cnt = bucket_li.len();
      for (idx, unit) in unit_li.into_iter().enumerate() {
        bucket_li[idx % bucket_cnt].push(unit);
      }
      thread::scope(|s| {
        for bucket in bucket_li {
          let tx = tx.clone();
          s.spawn(move || {
            for unit in bucket {
              if !self.walk_unit(unit, &tx) {
                break;
              }
            }
          });
        }
      });
    }
    let _ = tx.send(ScanStreamMsg::Done);
  }

  /// Walks `root` (or `root/<subdir>`) in parallel, returning sorted files while
  /// loading every encountered `.gitignore` matcher so [`Self::is_ignored`] needs
  /// zero filesystem I/O.
  #[cfg(feature = "cli")]
  pub fn scan(&mut self, subdir: Option<&WillowPath>) -> Result<Vec<ScannedFile>> {
    let mut gi_map = HashMap::new();
    let walk_root = scoped_walk_root(&self.root, subdir);
    let has_subdir = subdir.is_some_and(|sub| !sub.is_empty());
    let root_missing = if has_subdir {
      if let Some(sub) = subdir {
        match rel_to_fs_path(&self.root, sub.as_rel()) {
          Ok(_) => match fs::symlink_metadata(&walk_root) {
            Ok(meta) => meta.file_type().is_symlink(),
            Err(err) if err.kind() == ErrorKind::NotFound => true,
            Err(err) => return Err(err.into()),
          },
          Err(Error::Io(err)) if err.kind() == ErrorKind::NotFound => true,
          Err(err) => return Err(err),
        }
      } else {
        true
      }
    } else {
      !walk_root.exists()
    };
    if root_missing {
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
    thread::scope(|s| {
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
