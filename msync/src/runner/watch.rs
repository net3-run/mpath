#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::{
  collections::VecDeque,
  fs,
  path::{Path as FsPath, PathBuf},
  pin::pin,
  rc::Rc,
  time::{Duration, UNIX_EPOCH},
};

use ihash::{HashSet, HashSetExt};
use mpath_link::LinkAddr;
use qio::{
  Either, current_driver, select, spawn_local,
  sync::{AbortSource, Notify},
  time::{sleep, timeout},
  watch::{DirEvent, WatchFilter, dir_watch_close, dir_watch_next, dir_watch_open},
};

use super::build_auth;
use crate::{
  cli::CommonOpt,
  engine::{SyncConfig, SyncStats, run_bidi_sync, run_push},
  error::Result,
  ignore::{IgnoreConfig, IgnoreFilter, is_reserved_os, rel_path_string},
  json::format_stat_json,
  model::Path as WillowPath,
  pipeline::build_io_runtime,
  space::rel_to_fs_path,
};

const WATCH_DEBOUNCE_MIN_MS: u64 = 100;
const WATCH_FALLBACK_POLL_MS: u64 = 1_000;
const WATCH_DIR_MAX: usize = 128;

type FileSnapshot = Vec<(String, u64, u64)>;

#[derive(Clone, Copy)]
enum WatchKind {
  Push,
  Bidi,
}

struct WatchSet {
  stop: Rc<AbortSource>,
  all_covered: bool,
}

impl Drop for WatchSet {
  fn drop(&mut self) {
    self.stop.abort();
  }
}

pub(super) fn watch_push_loop(
  root: &FsPath,
  subdir: Option<WillowPath>,
  single_file: Option<PathBuf>,
  peer_addr_li: Vec<LinkAddr>,
  cfg: SyncConfig,
  common: &CommonOpt,
) -> Result<()> {
  run_watch_loop(
    WatchKind::Push,
    root,
    subdir,
    single_file,
    peer_addr_li,
    cfg,
    common,
  )
}

pub(super) fn watch_bidi_loop(
  root: &FsPath,
  subdir: Option<WillowPath>,
  peer_addr_li: Vec<LinkAddr>,
  cfg: SyncConfig,
  common: &CommonOpt,
) -> Result<()> {
  run_watch_loop(
    WatchKind::Bidi,
    root,
    subdir,
    None,
    peer_addr_li,
    cfg,
    common,
  )
}

fn run_watch_loop(
  kind: WatchKind,
  root: &FsPath,
  subdir: Option<WillowPath>,
  single_file: Option<PathBuf>,
  peer_addr_li: Vec<LinkAddr>,
  cfg: SyncConfig,
  common: &CommonOpt,
) -> Result<()> {
  let rt = build_io_runtime(cfg.pin_cpu)?;
  rt.block_on(async move {
    let mut prev = take_snapshot(root, subdir.as_ref(), single_file.as_deref(), common)?;
    let debounce = Duration::from_millis(cfg.watch_debounce_ms.max(WATCH_DEBOUNCE_MIN_MS));
    let fallback_poll = Duration::from_millis(WATCH_FALLBACK_POLL_MS);
    let notify = Rc::new(Notify::new());
    let mut watches = spawn_dir_watches(
      root,
      subdir.as_ref(),
      single_file.as_deref(),
      common,
      &notify,
    );

    loop {
      if watches.all_covered {
        notify.notified().await;
      } else {
        let _ = timeout(fallback_poll, notify.notified()).await;
      }
      sleep(debounce).await;

      let next = take_snapshot(root, subdir.as_ref(), single_file.as_deref(), common)?;
      if next != prev {
        let auth = build_auth(
          match kind {
            WatchKind::Push => "push",
            WatchKind::Bidi => "sync",
          },
          root,
          common,
        )?;
        let stat = match kind {
          WatchKind::Push => run_push(peer_addr_li.clone(), cfg.clone(), auth).await?,
          WatchKind::Bidi => run_bidi_sync(peer_addr_li.clone(), cfg.clone(), auth).await?,
        };
        emit_watch_stat(&stat, common.json);
        prev = match kind {
          WatchKind::Push => next,
          WatchKind::Bidi => take_snapshot(root, subdir.as_ref(), None, common)?,
        };
        if single_file.is_none() {
          watches = spawn_dir_watches(root, subdir.as_ref(), None, common, &notify);
        }
      }
    }
  })
}

fn spawn_dir_watches(
  root: &FsPath,
  subdir: Option<&WillowPath>,
  single_file: Option<&FsPath>,
  common: &CommonOpt,
  notify: &Rc<Notify>,
) -> WatchSet {
  let stop = Rc::new(AbortSource::new());
  let (dir_li, mut all_covered) = collect_watch_dir_li(root, subdir, single_file, common);
  if dir_li.is_empty() {
    return WatchSet {
      stop,
      all_covered: false,
    };
  }
  let driver = current_driver();
  let mut opened = 0usize;
  for dir in dir_li {
    match dir_watch_open(&dir, WatchFilter::ALL) {
      Ok(watch) => {
        opened += 1;
        let drv = Rc::clone(&driver);
        let stop_rc = Rc::clone(&stop);
        let notify = Rc::clone(notify);
        spawn_local(async move {
          let mut ev_li: Vec<DirEvent> = Vec::new();
          let mut abort_fut = pin!(stop_rc.aborted());
          loop {
            ev_li.clear();
            let stop_now =
              match select(dir_watch_next(&drv, &watch, &mut ev_li), &mut abort_fut).await {
                Either::Left(Ok(cnt)) => {
                  if cnt > 0 {
                    notify.notify_one();
                  }
                  false
                }
                Either::Left(Err(_)) | Either::Right(()) => true,
              };
            if stop_now {
              break;
            }
          }
          let _ = dir_watch_close(watch);
        })
        .detach();
      }
      Err(_) => all_covered = false,
    }
  }
  WatchSet {
    stop,
    all_covered: all_covered && opened > 0,
  }
}

/// Collects non-ignored real subdirectories up to `WATCH_DIR_MAX`, skipping
/// symlinks and deduplicating `(dev, ino)` pairs to prevent symlink loops.
#[must_use]
pub fn collect_watch_dir_li_for_root(
  root: &FsPath,
  subdir: Option<&WillowPath>,
  respect_gitignore: bool,
  ignore_file: Option<&FsPath>,
  ignore_rule_li: &[String],
) -> (Vec<PathBuf>, bool) {
  let base = match subdir {
    Some(sub) => {
      let rel = sub.as_rel();
      if rel.is_empty() {
        root.to_path_buf()
      } else {
        rel_to_fs_path(root, rel).unwrap_or_else(|_| root.to_path_buf())
      }
    }
    None => root.to_path_buf(),
  };
  let Ok(filter) = IgnoreFilter::new(
    root,
    IgnoreConfig {
      respect_gitignore,
      ignore_file: ignore_file.map(FsPath::to_path_buf),
      ignore_rule_li: ignore_rule_li.to_vec(),
    },
  ) else {
    return (vec![base], false);
  };
  let mut out = Vec::new();
  let mut queue = VecDeque::new();
  #[cfg(unix)]
  let mut visited_set: HashSet<(u64, u64)> = HashSet::new();
  if let Ok(base_meta) = fs::symlink_metadata(&base)
    && !base_meta.file_type().is_symlink()
    && base_meta.file_type().is_dir()
  {
    #[cfg(unix)]
    visited_set.insert((base_meta.dev(), base_meta.ino()));
    queue.push_back(base);
  }
  let mut all_covered = true;
  while let Some(dir) = queue.pop_front() {
    if out.len() >= WATCH_DIR_MAX {
      all_covered = false;
      break;
    }
    out.push(dir.clone());
    let Ok(rd) = fs::read_dir(&dir) else {
      continue;
    };
    for entry in rd.flatten() {
      let path = entry.path();
      let Ok(meta) = fs::symlink_metadata(&path) else {
        continue;
      };
      if meta.file_type().is_symlink()
        || !meta.file_type().is_dir()
        || is_reserved_os(&entry.file_name())
      {
        continue;
      }
      #[cfg(unix)]
      if !visited_set.insert((meta.dev(), meta.ino())) {
        continue;
      }
      if let Ok(rel) = path.strip_prefix(root)
        && let Some(rel_str) = rel_path_string(rel)
        && filter.is_ignored(&rel_str, true)
      {
        continue;
      }
      queue.push_back(path);
    }
  }
  (out, all_covered)
}

fn collect_watch_dir_li(
  root: &FsPath,
  subdir: Option<&WillowPath>,
  single_file: Option<&FsPath>,
  common: &CommonOpt,
) -> (Vec<PathBuf>, bool) {
  if let Some(file_path) = single_file {
    let dir = file_path
      .parent()
      .filter(|p| !p.as_os_str().is_empty())
      .unwrap_or(root)
      .to_path_buf();
    return (vec![dir], true);
  }
  collect_watch_dir_li_for_root(
    root,
    subdir,
    common.respect_gitignore,
    common.ignore_file.as_deref(),
    &common.exclude_li,
  )
}

fn emit_watch_stat(stat: &SyncStats, json: bool) {
  if json {
    println!("{}", format_stat_json(stat));
  } else if !stat.dry_run {
    println!(
      "watch-sync files={} logical_bytes={} wire_bytes={} reused_bytes={} elapsed_ms={}",
      stat.total_files, stat.logical_bytes, stat.wire_bytes, stat.reused_bytes, stat.elapsed_ms,
    );
  }
}

fn take_snapshot(
  root: &FsPath,
  subdir: Option<&WillowPath>,
  single_file: Option<&FsPath>,
  common: &CommonOpt,
) -> Result<FileSnapshot> {
  if let Some(file_path) = single_file {
    let name = file_path
      .file_name()
      .and_then(|n| n.to_str())
      .unwrap_or_default()
      .to_owned();
    let meta = fs::metadata(file_path)?;
    let mtime_ns = meta
      .modified()
      .ok()
      .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
      .map_or(0, |d| u64::try_from(d.as_nanos()).unwrap_or(u64::MAX));
    return Ok(vec![(name, meta.len(), mtime_ns)]);
  }
  let mut filter = IgnoreFilter::new(
    root,
    IgnoreConfig {
      respect_gitignore: common.respect_gitignore,
      ignore_file: common.ignore_file.clone(),
      ignore_rule_li: common.exclude_li.clone(),
    },
  )?;
  let scanned = filter.scan(subdir)?;
  Ok(
    scanned
      .into_iter()
      .map(|f| (f.rel_path, f.size, f.mtime_ns))
      .collect(),
  )
}
