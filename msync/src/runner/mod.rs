pub mod ssh;
mod watch;

use std::{
  fs,
  io::{self, IsTerminal, Write},
  net::{IpAddr, SocketAddr, ToSocketAddrs},
  path::{Path as FsPath, PathBuf},
  sync::mpsc::Sender,
  time::Duration,
};

use hio::time::sleep;
use log::warn;
use mpath_core::Error as MpError;
use mpath_link::LinkAddr;
use mpath_pubip::{
  LocalNetInfo, PubIpCfg, PubIpService, PubIpSnapshot, current as current_pubip,
  scan_local_iface_li,
};
use sonic_rs::json;
pub use watch::collect_watch_dir_li_for_root;
use watch::{watch_bidi_loop, watch_push_loop};

use crate::{
  auth::StandaloneSecretAuth,
  cli::{CommandOpt, CommonOpt, ProbeOpt, PullOpt, PushOpt, ServeOpt, SyncOpt},
  engine::{
    SyncConfig, SyncStats, bind_listener, bind_listener_addr_li, run_bidi_sync_blocking,
    run_pull_blocking, run_push_blocking, serve_conn,
  },
  error::{Error, Result},
  json::format_stat_json,
  model::Path as WillowPath,
  pipeline::build_io_runtime,
  security::{DEV_SECRET, SessionKey, wipe},
};

type PushTarget = (PathBuf, Option<WillowPath>, Option<PathBuf>);

const MIN_SERVE_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
/// Bounded retry budget for rebinding the fixed port set between sessions.
///
/// A closed UDP socket is released by the I/O core asynchronously on Linux, so
/// an immediate rebind of the same port can race the close and fail with
/// `EADDRINUSE`. Retrying briefly keeps OS-assigned ports fixed across
/// sessions without a platform-specific close barrier.
const REBIND_RETRY_MAX: u32 = 40;
/// Delay between rebind attempts.
const REBIND_RETRY_DELAY: Duration = Duration::from_millis(5);

/// True when `err` is a transient `EADDRINUSE` from a socket whose asynchronous
/// close has not completed yet. Binding goes through the multipath engine, so
/// the I/O error may arrive either directly or wrapped in [`MpError`].
fn is_addr_in_use(err: &Error) -> bool {
  match err {
    Error::Io(err) | Error::Mp(MpError::Io(err)) => err.kind() == io::ErrorKind::AddrInUse,
    _ => false,
  }
}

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

/// Resolves a peer endpoint specification (`IP:PORT`, `HOST:PORT`, or
/// `HOST:P1,P2,...`) into initial [`LinkAddr`] entries.
///
/// A single `host:port` entry is sufficient for both consecutive static ports
/// and OS-assigned random-fixed server ports: the 1-RTT `Hello`/`HelloAck`
/// handshake automatically discovers and expands to all advertised server ports.
/// Passing comma-separated ports (`host:p1,p2,...`) seeds all paths upfront.
pub fn resolve_peer_addr_li(spec: &str) -> Result<Vec<LinkAddr>> {
  if let Some((host_raw, port_spec)) = spec.rsplit_once(':')
    && port_spec.contains(',')
    && !port_spec.contains(']')
  {
    let mut port_li = Vec::new();
    for raw_port in port_spec.split(',') {
      let port: u16 = raw_port
        .trim()
        .parse()
        .map_err(|_| Error::InvalidArg(format!("invalid port '{raw_port}' in address: {spec}")))?;
      if port == 0 {
        return Err(Error::InvalidArg(format!(
          "port must be >= 1 in address: {spec}"
        )));
      }
      if !port_li.contains(&port) {
        port_li.push(port);
      }
    }
    let first_port = port_li
      .first()
      .copied()
      .ok_or_else(|| Error::InvalidArg(format!("empty port list in address: {spec}")))?;
    let base_sa = resolve_socket_addr(&format!("{host_raw}:{first_port}"))?;
    let addr_li = port_li
      .into_iter()
      .map(|port| {
        let mut sa = base_sa;
        sa.set_port(port);
        LinkAddr::from_socket_addr(sa)
      })
      .collect();
    return Ok(addr_li);
  }
  let base = resolve_socket_addr(spec)?;
  Ok(vec![LinkAddr::from_socket_addr(base)])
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
    CommandOpt::Probe(opt) => {
      run_probe(&opt)?;
      Ok(None)
    }
    CommandOpt::ClientStdio(opt) => ssh::run_client_stdio(opt).map(Some),
  }
}

/// Probes NAT posture and local interfaces, then prints the profile.
pub fn run_probe(opt: &ProbeOpt) -> Result<()> {
  let rt = build_io_runtime(opt.common.pin_cpu)?;
  let snap = rt.block_on(async {
    match current_pubip().filter(|snap| snap.v4.is_some() || snap.v6.is_some()) {
      Some(snap) => snap,
      None => {
        let cfg = PubIpCfg {
          enable_mirror_cold_start: false,
          ..PubIpCfg::default()
        };
        PubIpService::new(cfg).probe_once().await
      }
    }
  });
  drop(rt);
  let net = scan_local_iface_li();
  if opt.common.json {
    println!("{}", format_probe_json(&snap, &net));
  } else {
    println!(
      "nat_v4={:?} nat_v6={:?} pub_v4={:?} pub_v6={:?}",
      snap.nat_v4, snap.nat_v6, snap.v4, snap.v6
    );
    println!(
      "lan_v4={:?} overlay_v4={:?} overlay_v6={:?}",
      net.lan_v4_li, net.overlay_v4_li, net.overlay_v6_li
    );
  }
  Ok(())
}

/// Formats the probe snapshot and interface scan as single-line JSON.
#[must_use]
pub fn format_probe_json(snap: &PubIpSnapshot, net: &LocalNetInfo) -> String {
  let value = json!({
    "nat_v4": format!("{:?}", snap.nat_v4),
    "nat_v6": format!("{:?}", snap.nat_v6),
    "pub_v4": snap.v4.map(IpAddr::V4).map(|ip| ip.to_string()),
    "pub_v6": snap.v6.map(IpAddr::V6).map(|ip| ip.to_string()),
    "lan_v4_li": net.lan_v4_li.iter().map(|ip| ip.to_string()).collect::<Vec<_>>(),
    "lan_v6_li": Vec::<String>::new(),
    "overlay_v4_li": net.overlay_v4_li.iter().map(|ip| ip.to_string()).collect::<Vec<_>>(),
    "overlay_v6_li": net.overlay_v6_li.iter().map(|ip| ip.to_string()).collect::<Vec<_>>(),
  });
  sonic_rs::to_string(&value).unwrap_or_else(|_| "{}".to_owned())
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
  // Once OS assigns ports (including when `--listen` uses port 0), keep those
  // exact sockets fixed across idle accept timeouts and subsequent sessions.
  let mut fixed_addr_li: Option<Vec<SocketAddr>> = None;
  let rt = build_io_runtime(opt.common.pin_cpu)?;
  loop {
    let mut cfg = build_sync_config(&opt.dir, subdir.clone(), &opt.common);
    // Keep server stderr quiet for readiness parsing unless `-P/--progress` is explicit.
    cfg.progress = !opt.common.quiet && opt.common.progress;
    if cfg.mp.handshake_timeout < MIN_SERVE_HANDSHAKE_TIMEOUT {
      cfg.mp.handshake_timeout = MIN_SERVE_HANDSHAKE_TIMEOUT;
    }
    let (auth, session_key) = build_secure("serve", &opt.dir, &opt.common)?;
    cfg.session_key = Some(session_key);
    let listen = opt.listen;
    let saved_addr_li = fixed_addr_li.clone();
    let (bound_addr_li, outcome) = rt.block_on(async {
      let mut attempt = 0u32;
      let conn = loop {
        let conn_res = match saved_addr_li {
          Some(ref addr_li) => bind_listener_addr_li(addr_li, &cfg).await,
          None => bind_listener(listen, &cfg).await,
        };
        match conn_res {
          Ok(c) => break c,
          Err(err) if attempt < REBIND_RETRY_MAX && is_addr_in_use(&err) => {
            attempt += 1;
            sleep(REBIND_RETRY_DELAY).await;
          }
          Err(err) => return (None, ServeOutcome::BindErr(err)),
        }
      };
      let sa_li: Vec<SocketAddr> = conn
        .local_addr_li()
        .iter()
        .filter_map(|a| a.to_socket_addr().ok())
        .collect();
      let bound_addr = sa_li.first().copied().unwrap_or(listen);
      let port_cnt = conn.local_addr_li().len().max(1);
      if !printed_ready {
        let port_li: Vec<u16> = sa_li.iter().map(SocketAddr::port).collect();
        eprintln!("msync serve listening on {bound_addr} (ports={port_cnt}, udp={port_li:?})");
        let _ = io::stderr().flush();
        printed_ready = true;
      }
      if let Some(ref tx) = ready_tx {
        let _ = tx.send(bound_addr);
      }
      (
        Some(sa_li),
        ServeOutcome::Session(serve_conn(conn, cfg, auth).await),
      )
    });
    if fixed_addr_li.is_none()
      && let Some(sa_li) = bound_addr_li
      && !sa_li.is_empty()
    {
      fixed_addr_li = Some(sa_li);
    }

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
  let peer_addr_li = resolve_peer_addr_li(&opt.peer)?;
  let mut cfg = build_sync_config(&root, subdir.clone(), &opt.common);
  let (auth, session_key) = build_secure("push", &root, &opt.common)?;
  cfg.session_key = Some(session_key);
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
  let peer_addr_li = resolve_peer_addr_li(&opt.peer)?;
  let mut cfg = build_sync_config(&opt.dst, subdir, &opt.common);
  let (auth, session_key) = build_secure("pull", &opt.dst, &opt.common)?;
  cfg.session_key = Some(session_key);
  run_pull_blocking(peer_addr_li, cfg, auth)
}

/// Runs a bidirectional `sync` command (optional `--watch`).
pub fn run_bidi_cmd(opt: SyncOpt) -> Result<SyncStats> {
  if !opt.common.dry_run {
    ensure_dir(&opt.local_dir)?;
  }
  let subdir = parse_optional_subdir(opt.common.subdir.as_deref())?;
  let peer_addr_li = resolve_peer_addr_li(&opt.peer)?;
  let mut cfg = build_sync_config(&opt.local_dir, subdir.clone(), &opt.common);
  let (auth, session_key) = build_secure("sync", &opt.local_dir, &opt.common)?;
  cfg.session_key = Some(session_key);
  let stat = run_bidi_sync_blocking(peer_addr_li.clone(), cfg.clone(), auth)?;

  if opt.common.watch && !opt.common.dry_run {
    watch_bidi_loop(&opt.local_dir, subdir, peer_addr_li, cfg, &opt.common)?;
  }
  Ok(stat)
}

pub(super) fn resolve_push_target(src: &FsPath, raw_subdir: Option<&str>) -> Result<PushTarget> {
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
  cfg.tcp_conn_cnt = common.tcp_conn_cnt;
  cfg.cc_mode = common.cc_mode;
  cfg.compression_level = common.compress.to_level();
  cfg.compress_disabled = common.compress.is_disabled();
  cfg.delete = common.delete;
  cfg.dry_run = common.dry_run;
  cfg.progress = !common.quiet && (common.progress || !io::stderr().is_terminal());
  cfg.stall_timeout = Duration::from_secs(common.stall_timeout_secs);
  cfg
}

pub(super) fn build_auth(
  role: &str,
  root: &FsPath,
  common: &CommonOpt,
) -> Result<StandaloneSecretAuth> {
  Ok(build_secure(role, root, common)?.0)
}

/// Builds the shared-secret authenticator plus the AEAD session keys used by
/// the direct UDP/TCP data plane.
pub(super) fn build_secure(
  role: &str,
  root: &FsPath,
  common: &CommonOpt,
) -> Result<(StandaloneSecretAuth, SessionKey)> {
  let mut secret_raw = load_secret_raw(role, common)?;
  let session_key = SessionKey::derive(&secret_raw);
  let node_seed = format!("msync:{role}:{}", root.display());
  let subspace = StandaloneSecretAuth::subspace_from_seed(node_seed.as_bytes());
  let auth = if common.secret_ro {
    let rw_key = StandaloneSecretAuth::derive_rw_key(&secret_raw);
    let ro_key = StandaloneSecretAuth::derive_ro_key(&rw_key);
    StandaloneSecretAuth::read_only(ro_key, subspace)
  } else {
    StandaloneSecretAuth::read_write(&secret_raw, subspace)
  };
  wipe(&mut secret_raw);
  Ok((auth, session_key))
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
  if common.insecure_dev_secret {
    warn!("using built-in development secret for role '{role}'; never use this in production");
    return Ok(DEV_SECRET.to_vec());
  }
  Err(Error::MissingSecret)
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
