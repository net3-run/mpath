use std::{
  net::IpAddr,
  path::{Path, PathBuf},
  time::Duration,
};

use mpath_ctl::{ControlChannel, PeerEndpoint};
use mpath_ssh::{
  Error as SshError, RemoteSpec, SshAuthConfig, SshClient, SshControlChannel, SshTarget,
  StdioControlChannel, parse_remote_spec, shell_quote,
};

use super::{build_sync_config, ensure_dir, parse_optional_subdir, resolve_push_target};
use crate::{
  bootstrap::{SyncSetupReq, bootstrap_client_over_ctl, bootstrap_server_over_ctl, level_to_u8},
  cli::{ClientStdioOpt, CommonOpt, ServerOpt, SshTransferOpt},
  engine::{
    DEFAULT_TCP_CONN_CNT, DEFAULT_UDP_PORT_CNT, MAX_TCP_CONN_CNT, MAX_UDP_PORT_CNT, SyncConfig,
    SyncStats,
  },
  error::{Error, Result},
  pipeline::build_io_runtime,
  proto::SyncMode,
};

const SERVE_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// Runs an rsync-style SSH transfer (`msync [OPTS] <SRC> <DST>`): connects to the
/// remote SSH daemon without an external `ssh` subprocess, launches `msync --server`,
/// exchanges `MPCTL1` setup, runs NAT hole punching (or multipath TCP fallback), and
/// executes incremental sync.
pub fn run_ssh_transfer(opt: SshTransferOpt) -> Result<SyncStats> {
  let (local_raw, user, host, spec_port, remote_path) = match (
    parse_remote_spec(&opt.src),
    parse_remote_spec(&opt.dst),
    opt.push,
  ) {
    (
      RemoteSpec::Local(local),
      RemoteSpec::Remote {
        user,
        host,
        port,
        path,
      },
      true,
    ) => (local, user, host, port, path),
    (
      RemoteSpec::Remote {
        user,
        host,
        port,
        path,
      },
      RemoteSpec::Local(local),
      false,
    ) => (local, user, host, port, path),
    _ => {
      return Err(Error::InvalidArg(
        "invalid SSH endpoint specification".to_owned(),
      ));
    }
  };

  let mut target = SshTarget::resolve(
    &host,
    user.as_deref(),
    opt.ssh_port.or(spec_port),
    opt.identity_li.first().map(PathBuf::as_path),
    Some(opt.host_key_policy),
  );
  for extra_id in opt.identity_li.iter().skip(1) {
    if !target.identity_li.contains(extra_id) {
      target.identity_li.push(extra_id.clone());
    }
  }

  run_ssh_sync_with_target(
    &target,
    &SshAuthConfig::default(),
    SshSyncJob {
      local_path: local_raw,
      remote_path,
      push: opt.push,
      remote_bin: opt.remote_bin,
      tcp_only: opt.tcp_only,
      common: opt.common,
    },
  )
}

/// Parameters passed to [`run_ssh_sync_with_target`].
pub struct SshSyncJob {
  pub local_path: PathBuf,
  pub remote_path: String,
  pub push: bool,
  pub remote_bin: String,
  pub tcp_only: bool,
  pub common: CommonOpt,
}

/// Executes an SSH-bootstrapped transfer using an explicit [`SshTarget`] and
/// [`SshAuthConfig`] (shared by CLI and integration tests).
pub fn run_ssh_sync_with_target(
  target: &SshTarget,
  auth_cfg: &SshAuthConfig,
  job: SshSyncJob,
) -> Result<SyncStats> {
  let SshSyncJob {
    local_path,
    remote_path,
    push,
    remote_bin,
    tcp_only,
    common,
  } = job;
  let (mode, cfg) = build_ssh_client_cfg(&local_path, push, &common)?;
  let rt = build_io_runtime(cfg.pin_cpu)?;
  rt.block_on(async move {
    let client = SshClient::connect(target, auth_cfg).await?;
    let peer_ip = client.remote_ip();
    let cmd = format!(
      "{} --server --stall-timeout {}",
      shell_quote(&remote_bin),
      common.stall_timeout_secs
    );
    let chan = client.exec(&cmd).await?;
    let ep = PeerEndpoint::ssh(format!("{}@{}", target.user, target.host).as_bytes());
    let ctl = match SshControlChannel::handshake(chan, ep, remote_bin.clone()).await {
      Ok(ctl) => ctl,
      Err(SshError::RemoteCommandNotFound { cmd, stderr }) => {
        return Err(Error::RemoteBinMissing {
          bin: cmd,
          host: target.host.clone(),
          stderr,
        });
      }
      Err(err) => return Err(err.into()),
    };

    let mut secret = [0u8; 32];
    getrandom::fill(&mut secret)?;
    let req = build_client_req(mode, &cfg, remote_path, tcp_only, secret, Some(peer_ip));
    let stat = bootstrap_client_over_ctl(&ctl, Some(peer_ip), cfg, req).await?;
    let _ = ctl.close().await;
    Ok(stat)
  })
}

fn build_client_req(
  mode: SyncMode,
  cfg: &SyncConfig,
  remote_path: String,
  tcp_only: bool,
  secret: [u8; 32],
  peer_ip: Option<IpAddr>,
) -> SyncSetupReq {
  SyncSetupReq {
    mode,
    remote_path,
    port_cnt: u16::try_from(cfg.port_cnt.clamp(1, MAX_UDP_PORT_CNT))
      .unwrap_or(u16::try_from(DEFAULT_UDP_PORT_CNT).unwrap_or(4)),
    tcp_conn_cnt: u16::try_from(cfg.tcp_conn_cnt.clamp(1, MAX_TCP_CONN_CNT))
      .unwrap_or(u16::try_from(DEFAULT_TCP_CONN_CNT).unwrap_or(3)),
    cc_mode: cfg.cc_mode,
    delete: cfg.delete,
    dry_run: cfg.dry_run,
    conflict_policy: cfg.conflict_policy,
    tcp_only,
    compress_disabled: cfg.compress_disabled,
    compression_level_u8: level_to_u8(cfg.compression_level),
    respect_gitignore: cfg.respect_gitignore,
    exclude_li: cfg.ignore_rule_li.clone(),
    subdir: cfg.subdir.as_ref().map(ToString::to_string),
    secret,
    peer_visible_ip: peer_ip,
  }
}

fn build_ssh_client_cfg(
  local_path: &Path,
  push: bool,
  common: &CommonOpt,
) -> Result<(SyncMode, SyncConfig)> {
  if push {
    let (root, subdir, _single_file) = resolve_push_target(local_path, common.subdir.as_deref())?;
    let mut cfg = build_sync_config(&root, subdir, common);
    cfg.mode = SyncMode::Push;
    Ok((SyncMode::Push, cfg))
  } else {
    if !common.dry_run {
      ensure_dir(local_path)?;
    }
    let subdir = parse_optional_subdir(common.subdir.as_deref())?;
    let mut cfg = build_sync_config(local_path, subdir, common);
    cfg.mode = SyncMode::Pull;
    Ok((SyncMode::Pull, cfg))
  }
}

/// Runs `msync --server` reading/writing `MPCTL1` + control frames over stdio
/// pipes and serving one NAT-punched or TCP-fallback multipath sync session.
pub fn run_stdio_server(opt: ServerOpt) -> Result<SyncStats> {
  // Empty root indicates unconfined `--server` unless `--dir` is explicitly given.
  let root = opt.dir.unwrap_or_default();
  let mut base_cfg = build_sync_config(&root, None, &opt.common);
  // Keep remote `--server` stderr quiet unless `-P/--progress` is explicit.
  base_cfg.progress = !opt.common.quiet && opt.common.progress;
  if base_cfg.mp.handshake_timeout < SERVE_HANDSHAKE_TIMEOUT {
    base_cfg.mp.handshake_timeout = SERVE_HANDSHAKE_TIMEOUT;
  }
  let ep = PeerEndpoint::ssh(b"stdio-peer");
  let ctl = StdioControlChannel::stdio(ep)?;
  let rt = build_io_runtime(base_cfg.pin_cpu)?;
  rt.block_on(async move {
    let stat = bootstrap_server_over_ctl(&ctl, base_cfg).await?;
    let _ = ctl.close().await;
    Ok(stat)
  })
}

/// Runs `msync client-stdio`, driving the control plane over this process's
/// `stdin`/`stdout` while UDP/TCP punching and sync run peer-to-peer.
pub fn run_client_stdio(opt: ClientStdioOpt) -> Result<SyncStats> {
  let mode = if opt.pull {
    SyncMode::Pull
  } else {
    SyncMode::Push
  };
  let (root, subdir) = if opt.pull {
    if !opt.common.dry_run {
      ensure_dir(&opt.src)?;
    }
    (
      opt.src.clone(),
      parse_optional_subdir(opt.common.subdir.as_deref())?,
    )
  } else {
    let (root, subdir, _single_file) = resolve_push_target(&opt.src, opt.common.subdir.as_deref())?;
    (root, subdir)
  };
  let mut cfg = build_sync_config(&root, subdir, &opt.common);
  cfg.mode = mode;
  // `client-stdio --json` writes its JSON payload to stderr; suppress progress unless `-P`.
  if opt.common.json && !opt.common.progress {
    cfg.progress = false;
  }

  let mut secret = [0u8; 32];
  getrandom::fill(&mut secret)?;
  let req = build_client_req(
    mode,
    &cfg,
    opt.remote_path,
    opt.tcp_only,
    secret,
    opt.peer_ip,
  );
  let ep = PeerEndpoint::ssh(b"stdio-client");
  let ctl = StdioControlChannel::stdio(ep)?;
  let peer_ip = opt.peer_ip;
  let rt = build_io_runtime(cfg.pin_cpu)?;
  rt.block_on(async move {
    let stat = bootstrap_client_over_ctl(&ctl, peer_ip, cfg, req).await?;
    let _ = ctl.close().await;
    Ok(stat)
  })
}
