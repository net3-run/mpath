//! `bbb --restart`: stop and relaunch the per-user daemon locally or on an SSH host.

use std::{path::PathBuf, time::Duration};

use mpath_ssh::{HostKeyPolicy, SshAuthConfig, SshClient, SshTarget, shell_quote};
use qio::{Runtime, time::timeout};

use crate::{
  Error, Result,
  ipc::{daemon_extra_arg_li, default_sock_path, ensure_daemon_pid, stop_daemon},
};

const REMOTE_RESTART_TIMEOUT: Duration = Duration::from_secs(30);

/// Parameters for `bbb --restart`.
#[derive(Clone, Debug)]
pub struct RestartOpt {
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
pub fn run_restart(opt: RestartOpt) -> Result<()> {
  match opt.host.as_deref() {
    Some(host) => run_restart_remote(&opt, host),
    None => run_restart_local(&opt),
  }
}

/// Stops (if running) and relaunches the per-user daemon on this machine.
pub fn run_restart_local(opt: &RestartOpt) -> Result<()> {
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
  let target = SshTarget::resolve(
    host,
    opt.user.as_deref(),
    opt.ssh_port,
    opt.identity_opt.as_deref(),
    Some(opt.host_key_policy),
  );
  let mut cmd = shell_quote_remote_bin(&opt.remote_bin);
  cmd.push_str(" --restart");
  if let Some(ref sock) = opt.sock {
    cmd.push_str(&format!(" --sock {}", shell_quote(&sock.to_string_lossy())));
  }
  cmd.push_str(&format!(
    " --ports {} --daemon-idle {}",
    opt.port_cnt, opt.daemon_idle_sec
  ));

  Runtime::new()?.block_on(async move {
    // The whole remote round trip is bounded: a black-holed host must not hang the CLI.
    let (out, stderr, code) = timeout(REMOTE_RESTART_TIMEOUT, async {
      let ssh = SshClient::connect(&target, &SshAuthConfig::default()).await?;
      let mut chan = ssh.exec(&cmd).await?;
      let mut out = String::new();
      while let Some(chunk) = chan.read_stdout_chunk().await? {
        out.push_str(&String::from_utf8_lossy(&chunk));
      }
      let code = chan.finish_exit_status().await;
      Ok::<_, Error>((out, chan.stderr(), code))
    })
    .await
    .map_err(|_| Error::Timeout)??;

    if code == Some(0) {
      print!("{out}");
      if !stderr.trim().is_empty() {
        eprint!("{stderr}");
      }
      return Ok(());
    }
    let detail = if stderr.trim().is_empty() {
      out.trim()
    } else {
      stderr.trim()
    };
    // clap exits 2 on unknown flags and translates the message, so trust the exit code too.
    let outdated =
      code == Some(2) || stderr.contains("unexpected argument") || stderr.contains("unrecognized");
    let hint = if outdated {
      "; the remote bbb binary does not support --restart yet, update it first"
    } else {
      ""
    };
    Err(Error::Remote(format!(
      "remote `bbb --restart` failed (exit {}{hint}): {detail}",
      code.map_or_else(|| "?".to_string(), |c| c.to_string())
    )))
  })
}

fn shell_quote_remote_bin(remote_bin: &str) -> String {
  if remote_bin
    .bytes()
    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
  {
    remote_bin.to_string()
  } else {
    shell_quote(remote_bin)
  }
}
