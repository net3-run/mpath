use std::{
  fs,
  path::{Path as FsPath, PathBuf},
  time::{Duration, UNIX_EPOCH},
};

use compio::time::sleep;
use mpath_link::LinkAddr;

use super::build_auth;
use crate::{
  cli::CommonOpt,
  engine::{SyncConfig, SyncStats, run_bidi_sync_blocking, run_push_blocking},
  error::Result,
  ignore::{IgnoreConfig, IgnoreFilter},
  json::format_stat_json,
  model::Path as WillowPath,
  pipeline::build_io_runtime,
};

const WATCH_POLL_MS: u64 = 200;

type FileSnapshot = Vec<(String, u64, u64)>;

pub(super) fn watch_push_loop(
  root: &FsPath,
  subdir: Option<WillowPath>,
  single_file: Option<PathBuf>,
  peer_addr_li: Vec<LinkAddr>,
  cfg: SyncConfig,
  common: &CommonOpt,
) -> Result<()> {
  let mut prev = take_snapshot(root, subdir.as_ref(), single_file.as_deref(), common)?;
  let step = Duration::from_millis(cfg.watch_debounce_ms.max(WATCH_POLL_MS));
  loop {
    let sleep_rt = build_io_runtime(cfg.pin_cpu)?;
    sleep_rt.block_on(sleep(step));
    drop(sleep_rt);

    let next = take_snapshot(root, subdir.as_ref(), single_file.as_deref(), common)?;
    if next != prev {
      let auth = build_auth("push", root, common)?;
      let stat = run_push_blocking(peer_addr_li.clone(), cfg.clone(), auth)?;
      emit_watch_stat(&stat, common.json);
      prev = next;
    }
  }
}

pub(super) fn watch_bidi_loop(
  root: &FsPath,
  subdir: Option<WillowPath>,
  peer_addr_li: Vec<LinkAddr>,
  cfg: SyncConfig,
  common: &CommonOpt,
) -> Result<()> {
  let mut prev = take_snapshot(root, subdir.as_ref(), None, common)?;
  let step = Duration::from_millis(cfg.watch_debounce_ms.max(WATCH_POLL_MS));
  loop {
    let sleep_rt = build_io_runtime(cfg.pin_cpu)?;
    sleep_rt.block_on(sleep(step));
    drop(sleep_rt);

    let next = take_snapshot(root, subdir.as_ref(), None, common)?;
    if next != prev {
      let auth = build_auth("sync", root, common)?;
      let stat = run_bidi_sync_blocking(peer_addr_li.clone(), cfg.clone(), auth)?;
      emit_watch_stat(&stat, common.json);
      prev = take_snapshot(root, subdir.as_ref(), None, common)?;
    }
  }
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
  filter.preload_gitignore(subdir);
  let scanned = filter.walk(subdir)?;
  Ok(
    scanned
      .into_iter()
      .map(|f| (f.rel_path, f.size, f.mtime_ns))
      .collect(),
  )
}
