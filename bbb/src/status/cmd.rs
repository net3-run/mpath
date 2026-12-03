//! `bbb --status`: render this machine's `bbb` processes, or a remote host's over SSH.

use std::{
  env, fs,
  path::{Path, PathBuf},
  time::Duration,
};

use mpath_ssh::HostKeyPolicy;

use super::{collect, human, json};
use crate::{RemoteCmdOpt, Result, ipc::default_sock_path, run_remote_bbb_cmd};

/// Budget for the whole remote round trip; a black-holed host must not hang the CLI.
const REMOTE_STATUS_TIMEOUT: Duration = Duration::from_secs(20);

/// Parameters for `bbb --status`.
#[derive(Clone, Debug)]
pub(crate) struct StatusOpt {
  pub user: Option<String>,
  pub host: Option<String>,
  pub ssh_port: Option<u16>,
  pub identity_opt: Option<PathBuf>,
  pub host_key_policy: HostKeyPolicy,
  pub remote_bin: String,
  pub sock: Option<PathBuf>,
  pub json: bool,
}

/// Prints local status, plus the remote host's status when a target is given.
pub(crate) fn run_status(opt: StatusOpt) -> Result<()> {
  let sock_path = default_sock_path(opt.sock.as_deref());
  let local_label = local_host_label(&sock_path);
  let report = collect(&sock_path);

  let Some(host) = opt.host.as_deref() else {
    if opt.json {
      println!("{}", json(&local_label, &report, 0));
    } else {
      print!("{}", human(&local_label, &report, 0));
    }
    return Ok(());
  };

  // The remote side renders itself: it owns its clock, locale and process table.
  let remote_out = run_status_remote(&opt, host)?;
  if opt.json {
    // Both halves are JSON objects, so they compose without re-parsing remotely.
    println!(
      "{{\"local\":{},\"remote\":{remote_out}}}",
      json(&local_label, &report, 0)
    );
  } else {
    print!("{}", human(&local_label, &report, 0));
    println!();
    print!("{remote_out}");
  }
  Ok(())
}

fn run_status_remote(opt: &StatusOpt, host: &str) -> Result<String> {
  let out = run_remote_bbb_cmd(RemoteCmdOpt {
    user: opt.user.as_deref(),
    host,
    ssh_port: opt.ssh_port,
    identity_opt: opt.identity_opt.as_deref(),
    host_key_policy: opt.host_key_policy,
    remote_bin: &opt.remote_bin,
    flag: "--status",
    args: if opt.json { "--json" } else { "" },
    sock: opt.sock.as_deref(),
    timeout: REMOTE_STATUS_TIMEOUT,
  })?;
  Ok(out.trim().to_owned())
}

/// Local label for the report header: `user@host · socket`.
fn local_host_label(sock_path: &Path) -> String {
  let user = env::var("USER")
    .or_else(|_| env::var("USERNAME"))
    .unwrap_or_else(|_| "?".to_owned());
  let host = env::var("HOSTNAME")
    .ok()
    .filter(|h| !h.is_empty())
    .or_else(|| {
      fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
    })
    .unwrap_or_else(|| "local".to_owned());
  format!("{user}@{host} · {}", sock_path.display())
}
