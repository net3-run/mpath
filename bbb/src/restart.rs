//! `bbb --restart`: stop and relaunch the per-user daemon locally or on an SSH host.

use std::{path::PathBuf, time::Duration};

use hio::Runtime;
use mpath_ssh::HostKeyPolicy;

use crate::{
  Error, RemoteCmdOpt, Result,
  ipc::{daemon_extra_arg_li, default_sock_path, ensure_daemon_pid, stop_daemon},
  run_remote_bbb_cmd,
};

const REMOTE_RESTART_TIMEOUT: Duration = Duration::from_secs(30);

/// Parameters for `bbb --restart`.
#[derive(Clone, Debug)]
pub(crate) struct RestartOpt {
  pub user: Option<String>,
  pub host: Option<String>,
  pub ssh_port: Option<u16>,
  pub identity_opt: Option<PathBuf>,
  pub host_key_policy: HostKeyPolicy,
  pub remote_bin: String,
  pub sock: Option<PathBuf>,
  pub port_cnt: u16,
  pub daemon_idle_sec: u64,
}

/// Restarts the local daemon, or a remote one when `host` is set.
pub(crate) fn run_restart(opt: RestartOpt) -> Result<()> {
  match opt.host.as_deref() {
    Some(host) => run_restart_remote(&opt, host),
    None => run_restart_local(&opt),
  }
}

/// Stops (if running) and relaunches the per-user daemon on this machine.
fn run_restart_local(opt: &RestartOpt) -> Result<()> {
  let sock_path = default_sock_path(opt.sock.as_deref());
  let extra_arg_li = daemon_extra_arg_li(opt.port_cnt, opt.daemon_idle_sec);
  let shown = sock_path.display().to_string();
  let (stopped, pid) = Runtime::new()?.block_on(async move {
    let stopped = stop_daemon(&sock_path).await?;
    let pid = ensure_daemon_pid(&sock_path, &extra_arg_li).await?;
    Ok::<_, Error>((stopped, pid))
  })?;
  match stopped {
    Some(old_pid) => println!("bbb: daemon restarted on {shown} (pid {old_pid} -> {pid})"),
    None => println!("bbb: daemon started on {shown} (pid {pid})"),
  }
  Ok(())
}

/// Restarts the daemon on `host` by invoking `<remote-bin> --restart` over SSH.
fn run_restart_remote(opt: &RestartOpt, host: &str) -> Result<()> {
  let args = format!(
    "--ports {} --daemon-idle {}",
    opt.port_cnt, opt.daemon_idle_sec
  );
  let out = run_remote_bbb_cmd(RemoteCmdOpt {
    user: opt.user.as_deref(),
    host,
    ssh_port: opt.ssh_port,
    identity_opt: opt.identity_opt.as_deref(),
    host_key_policy: opt.host_key_policy,
    remote_bin: &opt.remote_bin,
    flag: "--restart",
    args: &args,
    sock: opt.sock.as_deref(),
    timeout: REMOTE_RESTART_TIMEOUT,
  })?;
  print!("{out}");
  Ok(())
}
