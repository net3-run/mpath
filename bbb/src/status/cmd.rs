//! `bbb --status`: render this machine's `bbb` processes, or a remote host's over SSH.

use std::{path::PathBuf, time::Duration};

use mpath_ssh::{HostKeyPolicy, SshAuthConfig, SshClient, SshTarget, shell_quote};
use qio::{Runtime, time::timeout};

use super::{collect, human, json};
use crate::{Error, Result, ipc::default_sock_path};

/// Budget for the whole remote round trip; a black-holed host must not hang the CLI.
const REMOTE_STATUS_TIMEOUT: Duration = Duration::from_secs(20);

/// Parameters for `bbb --status`.
#[derive(Clone, Debug)]
pub struct StatusOpt {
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
pub fn run_status(opt: StatusOpt) -> Result<()> {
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
  let target = SshTarget::resolve(
    host,
    opt.user.as_deref(),
    opt.ssh_port,
    opt.identity_opt.as_deref(),
    Some(opt.host_key_policy),
  );
  let mut cmd = shell_quote_remote_bin(&opt.remote_bin);
  cmd.push_str(" --status");
  if opt.json {
    cmd.push_str(" --json");
  }
  if let Some(ref sock) = opt.sock {
    cmd.push_str(&format!(" --sock {}", shell_quote(&sock.to_string_lossy())));
  }

  Runtime::new()?.block_on(async move {
    let (out, stderr, code) = timeout(REMOTE_STATUS_TIMEOUT, async {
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
      return Ok(out.trim().to_owned());
    }
    let detail = if stderr.trim().is_empty() {
      out.trim()
    } else {
      stderr.trim()
    };
    // clap exits 2 on unknown flags, which is also how an outdated remote binary answers.
    let outdated =
      code == Some(2) || stderr.contains("unexpected argument") || stderr.contains("unrecognized");
    let hint = if outdated {
      "; the remote bbb binary does not support --status yet, update it first"
    } else {
      ""
    };
    Err(Error::Remote(format!(
      "remote `bbb --status` failed (exit {}{hint}): {detail}",
      code.map_or_else(|| "?".to_string(), |c| c.to_string())
    )))
  })
}

/// Local label for the report header: `user@host · socket`.
fn local_host_label(sock_path: &std::path::Path) -> String {
  let user = std::env::var("USER")
    .or_else(|_| std::env::var("USERNAME"))
    .unwrap_or_else(|_| "?".to_owned());
  let host = std::env::var("HOSTNAME")
    .ok()
    .filter(|h| !h.is_empty())
    .or_else(|| {
      std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
    })
    .unwrap_or_else(|| "local".to_owned());
  format!("{user}@{host} · {}", sock_path.display())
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
