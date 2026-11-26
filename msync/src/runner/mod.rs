pub mod ssh;
mod watch;

use std::{
  fs,
  io::{self, Write},
  net::{SocketAddr, ToSocketAddrs},
  path::{Path as FsPath, PathBuf},
  sync::mpsc::Sender,
  time::Duration,
};

use log::warn;
use mpath_core::Error as MpError;
use mpath_link::LinkAddr;
use watch::{watch_bidi_loop, watch_push_loop};

use crate::{
  auth::StandaloneSecretAuth,
  cli::{CommandOpt, CommonOpt, PullOpt, PushOpt, ServeOpt, SyncOpt},
  engine::{
    SyncConfig, SyncStats, bind_listener, run_bidi_sync_blocking, run_pull_blocking,
    run_push_blocking, serve_conn,
  },
  error::{Error, Result},
  json::format_stat_json,
  model::Path as WillowPath,
  pipeline::build_io_runtime,
};

const DEFAULT_SECRET: &[u8] = b"msync-default-secret";
const MIN_SERVE_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// Resolves an `IP:PORT` or `HOST:PORT` string into a [`SocketAddr`].
pub fn resolve_socket_addr(spec: &str) -> Result<SocketAddr> {
  if let Ok(addr) = spec.parse::<SocketAddr>() {
    return Ok(addr);
  }
  let mut iter = spec.to_socket_addrs()?;
  iter
    .next()
    .ok_or_else(|| Error::InvalidArg(format!("unable to resolve address: {spec}")))
}

/// Builds `port_cnt` sequential peer addresses `[base.ip():base.port() .. +port_cnt)`.
#[must_use]
pub fn build_peer_addr_li(base: SocketAddr, port_cnt: usize) -> Vec<LinkAddr> {
  let cnt = port_cnt.max(1);
  let mut addr_li = Vec::with_capacity(cnt);
  for offset in 0..cnt {
    let mut addr = base;
    if base.port() != 0 {
      let port = base
        .port()
        .saturating_add(u16::try_from(offset).unwrap_or(u16::MAX));
      addr.set_port(port);
    }
    addr_li.push(LinkAddr::from_socket_addr(addr));
  }
  addr_li
}

/// Executes a parsed [`CommandOpt`] and returns final [`SyncStats`] when applicable.
pub fn run_command(cmd: CommandOpt) -> Result<Option<SyncStats>> {
  match cmd {
    CommandOpt::Serve(opt) => run_serve(opt),
    CommandOpt::Push(opt) => run_push_cmd(opt).map(Some),
    CommandOpt::Pull(opt) => run_pull_cmd(opt).map(Some),
    CommandOpt::Sync(opt) => run_bidi_cmd(opt).map(Some),
    CommandOpt::SshTransfer(opt) => ssh::run_ssh_transfer(opt).map(Some),
    CommandOpt::Server(opt) => {
      ssh::run_stdio_server(opt)?;
      Ok(None)
    }
  }
}

enum ServeOutcome {
  BindErr(Error),
  Session(Result<SyncStats>),
}

/// Runs the multi-port sync server (`--once` / `--max-sessions` / unlimited loop).
pub fn run_serve(opt: ServeOpt) -> Result<Option<SyncStats>> {
  run_serve_notify(opt, None)
}

/// Runs the multi-port sync server, notifying `ready_tx` after each listener bind.
pub fn run_serve_notify(
  opt: ServeOpt,
  ready_tx: Option<Sender<SocketAddr>>,
) -> Result<Option<SyncStats>> {
  ensure_dir(&opt.dir)?;
  let subdir = parse_optional_subdir(opt.common.subdir.as_deref())?;
  let mut completed_cnt: u64 = 0;
  let mut printed_ready = false;

  loop {
    let mut cfg = build_sync_config(&opt.dir, subdir.clone(), &opt.common);
    if cfg.mp.handshake_timeout < MIN_SERVE_HANDSHAKE_TIMEOUT {
      cfg.mp.handshake_timeout = MIN_SERVE_HANDSHAKE_TIMEOUT;
    }
    let auth = build_auth("serve", &opt.dir, &opt.common)?;
    let listen = opt.listen;
    let rt = build_io_runtime(cfg.pin_cpu)?;
    let outcome = rt.block_on(async {
      let conn = match bind_listener(listen, &cfg).await {
        Ok(c) => c,
        Err(err) => return ServeOutcome::BindErr(err),
      };
      let bound_addr = conn
        .local_addr_li()
        .first()
        .and_then(|a| a.to_socket_addr().ok())
        .unwrap_or(listen);
      let port_cnt = conn.local_addr_li().len().max(1);
      if !printed_ready {
        eprintln!("msync serve listening on {bound_addr} (ports={port_cnt})");
        let _ = io::stderr().flush();
        printed_ready = true;
      }
      if let Some(ref tx) = ready_tx {
        let _ = tx.send(bound_addr);
      }
      ServeOutcome::Session(serve_conn(conn, cfg, auth).await)
    });
    drop(rt);

    match outcome {
      ServeOutcome::BindErr(err) => return Err(err),
      ServeOutcome::Session(Ok(stat)) => {
        completed_cnt += 1;
        let finished_all = opt
          .max_session_cnt
          .is_some_and(|limit| completed_cnt >= limit);
        if opt.common.json && opt.max_session_cnt.is_none() {
          println!("{}", format_stat_json(&stat));
        }
        if finished_all {
          return Ok(Some(stat));
        }
      }
      ServeOutcome::Session(Err(Error::Mp(MpError::Handshake)))
        if opt.max_session_cnt.is_none() =>
      {
        // Idle accept timeout while waiting for the next client in daemon mode.
      }
      ServeOutcome::Session(Err(err)) if opt.max_session_cnt.is_none() => {
        warn!("serve session failed: {err}");
      }
      ServeOutcome::Session(Err(err)) => return Err(err),
    }
  }
}

/// Runs a `push` command (directory or single-file, optional `--watch`).
pub fn run_push_cmd(opt: PushOpt) -> Result<SyncStats> {
  let (root, subdir, single_file) = resolve_push_target(&opt.src, opt.common.subdir.as_deref())?;
  let peer_base = resolve_socket_addr(&opt.peer)?;
  let peer_addr_li = build_peer_addr_li(peer_base, opt.common.port_cnt);
  let cfg = build_sync_config(&root, subdir.clone(), &opt.common);
  let auth = build_auth("push", &root, &opt.common)?;
  let stat = run_push_blocking(peer_addr_li.clone(), cfg.clone(), auth)?;

  if opt.common.watch && !opt.common.dry_run {
    watch_push_loop(&root, subdir, single_file, peer_addr_li, cfg, &opt.common)?;
  }
  Ok(stat)
}

/// Runs a `pull` command.
pub fn run_pull_cmd(opt: PullOpt) -> Result<SyncStats> {
  if !opt.common.dry_run {
    ensure_dir(&opt.dst)?;
  }
  let subdir = parse_optional_subdir(opt.common.subdir.as_deref())?;
  let peer_base = resolve_socket_addr(&opt.peer)?;
  let peer_addr_li = build_peer_addr_li(peer_base, opt.common.port_cnt);
  let cfg = build_sync_config(&opt.dst, subdir, &opt.common);
  let auth = build_auth("pull", &opt.dst, &opt.common)?;
  run_pull_blocking(peer_addr_li, cfg, auth)
}

/// Runs a bidirectional `sync` command (optional `--watch`).
pub fn run_bidi_cmd(opt: SyncOpt) -> Result<SyncStats> {
  if !opt.common.dry_run {
    ensure_dir(&opt.local_dir)?;
  }
  let subdir = parse_optional_subdir(opt.common.subdir.as_deref())?;
  let peer_base = resolve_socket_addr(&opt.peer)?;
  let peer_addr_li = build_peer_addr_li(peer_base, opt.common.port_cnt);
  let cfg = build_sync_config(&opt.local_dir, subdir.clone(), &opt.common);
  let auth = build_auth("sync", &opt.local_dir, &opt.common)?;
  let stat = run_bidi_sync_blocking(peer_addr_li.clone(), cfg.clone(), auth)?;

  if opt.common.watch && !opt.common.dry_run {
    watch_bidi_loop(&opt.local_dir, subdir, peer_addr_li, cfg, &opt.common)?;
  }
  Ok(stat)
}

pub(super) fn resolve_push_target(
  src: &FsPath,
  raw_subdir: Option<&str>,
) -> Result<(PathBuf, Option<WillowPath>, Option<PathBuf>)> {
  let meta = fs::metadata(src).map_err(|err| {
    Error::InvalidArg(format!(
      "source path '{}' unavailable: {err}",
      src.display()
    ))
  })?;
  let parsed_subdir = parse_optional_subdir(raw_subdir)?;
  if meta.is_dir() {
    return Ok((src.to_path_buf(), parsed_subdir, None));
  }
  if !meta.is_file() {
    return Err(Error::InvalidArg(format!(
      "source '{}' must be a regular file or directory",
      src.display()
    )));
  }

  let file_name = src
    .file_name()
    .and_then(|n| n.to_str())
    .ok_or_else(|| Error::InvalidArg("source file name is not valid UTF-8".to_owned()))?;
  let file_willow = WillowPath::parse(file_name)?;
  if let Some(ref sub) = parsed_subdir
    && *sub != file_willow
  {
    return Err(Error::InvalidArg(
      "cannot specify a different --subdir or REMOTE_SUBDIR when pushing a single file".to_owned(),
    ));
  }
  let raw_parent = match src.parent() {
    Some(p) if !p.as_os_str().is_empty() => p,
    _ => FsPath::new("."),
  };
  let root = fs::canonicalize(raw_parent)?;
  let abs_file = root.join(file_name);
  Ok((root, Some(file_willow), Some(abs_file)))
}

pub(super) fn parse_optional_subdir(raw: Option<&str>) -> Result<Option<WillowPath>> {
  let Some(text) = raw else {
    return Ok(None);
  };
  let trimmed = text.trim();
  if trimmed.is_empty() || trimmed == "/" {
    return Ok(None);
  }
  Ok(Some(WillowPath::parse(trimmed)?))
}

pub(super) fn ensure_dir(dir: &FsPath) -> Result<()> {
  if dir.exists() {
    if !dir.is_dir() {
      return Err(Error::InvalidArg(format!(
        "path '{}' exists and is not a directory",
        dir.display()
      )));
    }
  } else {
    fs::create_dir_all(dir)?;
  }
  Ok(())
}

/// Builds a [`SyncConfig`] from parsed CLI options.
#[must_use]
pub fn build_sync_config(
  root: &FsPath,
  subdir: Option<WillowPath>,
  common: &CommonOpt,
) -> SyncConfig {
  let mut cfg = SyncConfig::new(root.to_path_buf());
  cfg.subdir = subdir;
  cfg.conflict_policy = common.conflict;
  cfg.respect_gitignore = common.respect_gitignore;
  if let Some(ref ignore_file) = common.ignore_file {
    cfg.ignore_file = Some(ignore_file.clone());
  }
  cfg.ignore_rule_li = common.exclude_li.clone();
  cfg.pin_cpu = common.pin_cpu;
  cfg.worker_cnt = common.worker_cnt;
  cfg.port_cnt = common.port_cnt;
  cfg.cc_mode = common.cc_mode;
  cfg.compression_level = common.compress.to_level();
  cfg.compress_disabled = common.compress.is_disabled();
  cfg.delete = common.delete;
  cfg.dry_run = common.dry_run;
  cfg
}

pub(super) fn build_auth(
  role: &str,
  root: &FsPath,
  common: &CommonOpt,
) -> Result<StandaloneSecretAuth> {
  let secret_raw = load_secret_raw(role, common)?;
  let node_seed = format!("msync:{role}:{}", root.display());
  let subspace = StandaloneSecretAuth::subspace_from_seed(node_seed.as_bytes());
  if common.secret_ro {
    let rw_key = StandaloneSecretAuth::derive_rw_key(&secret_raw);
    let ro_key = StandaloneSecretAuth::derive_ro_key(&rw_key);
    Ok(StandaloneSecretAuth::read_only(ro_key, subspace))
  } else {
    Ok(StandaloneSecretAuth::read_write(&secret_raw, subspace))
  }
}

fn load_secret_raw(role: &str, common: &CommonOpt) -> Result<Vec<u8>> {
  if let Some(ref path) = common.secret_file {
    let raw = fs::read(path)?;
    let trimmed = trim_trailing_eol(&raw);
    if trimmed.is_empty() {
      return Err(Error::EmptySecret(path.clone()));
    }
    return Ok(trimmed.to_vec());
  }
  if let Some(ref text) = common.secret {
    if text.is_empty() {
      return Err(Error::InvalidArg("--secret must not be empty".to_owned()));
    }
    return Ok(text.as_bytes().to_vec());
  }
  if role == "serve" {
    warn!(
      "using built-in default secret; pass --secret or --secret-file for production deployments"
    );
  }
  Ok(DEFAULT_SECRET.to_vec())
}

fn trim_trailing_eol(mut raw: &[u8]) -> &[u8] {
  while let Some(&last) = raw.last() {
    if last == b'\n' || last == b'\r' {
      raw = &raw[..raw.len() - 1];
    } else {
      break;
    }
  }
  raw
}
