#![cfg_attr(docsrs, feature(doc_cfg))]

//! Cross-platform multipath weak-network terminal and command runner (`bbb`).

mod attach;
#[doc(hidden)]
pub mod batch;
pub mod cli;
pub mod client;
pub mod daemon;
mod error;
pub mod exec;
pub mod ipc;
pub mod proto;
pub mod pty;
mod reconnect;
mod restart;
#[doc(hidden)]
pub mod serve_session;
pub mod status;
mod tty;

use std::{path::Path, time::Duration};

use attach::{run_attach, run_kill, run_list};
use cli::{CliMode, build_cli, parse_matches};
use client::{DirectClientOpt, SshClientOpt, run_direct_client, run_ssh_client};
use daemon::{DaemonCfg, run_daemon};
pub use error::{Error, Result};
use hio::{Runtime, time::timeout};
use ipc::default_sock_path;
use log::{LevelFilter, set_max_level};
use mpath_ssh::{HostKeyPolicy, SshAuthConfig, SshClient, SshTarget, shell_quote};
use restart::{RestartOpt, run_restart};
use serve_session::run_serve_session_stdio;
use status::{StatusOpt, run_status};

/// Quotes `remote_bin` for a POSIX shell only when it contains non-path characters.
pub(crate) fn shell_quote_bin(remote_bin: &str) -> String {
  if remote_bin
    .bytes()
    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
  {
    remote_bin.to_owned()
  } else {
    shell_quote(remote_bin)
  }
}

/// Parameters for running a one-shot `bbb <flag>` command on a remote SSH host.
pub(crate) struct RemoteCmdOpt<'a> {
  pub user: Option<&'a str>,
  pub host: &'a str,
  pub ssh_port: Option<u16>,
  pub identity_opt: Option<&'a Path>,
  pub host_key_policy: HostKeyPolicy,
  pub remote_bin: &'a str,
  pub flag: &'a str,
  pub args: &'a str,
  pub sock: Option<&'a Path>,
  pub timeout: Duration,
}

/// Executes `<remote-bin> <flag> [--sock <path>] <args>` over SSH and returns stdout.
pub(crate) fn run_remote_bbb_cmd(opt: RemoteCmdOpt<'_>) -> Result<String> {
  let target = SshTarget::resolve(
    opt.host,
    opt.user,
    opt.ssh_port,
    opt.identity_opt,
    Some(opt.host_key_policy),
  );
  let mut cmd = shell_quote_bin(opt.remote_bin);
  cmd.push(' ');
  cmd.push_str(opt.flag);
  if !opt.args.is_empty() {
    cmd.push(' ');
    cmd.push_str(opt.args);
  }
  if let Some(sock) = opt.sock {
    cmd.push_str(&format!(" --sock {}", shell_quote(&sock.to_string_lossy())));
  }

  Runtime::new()?.block_on(async move {
    let (out, stderr, code) = timeout(opt.timeout, async {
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
      if !stderr.trim().is_empty() {
        eprint!("{stderr}");
      }
      return Ok(out);
    }
    let detail = if stderr.trim().is_empty() {
      out.trim()
    } else {
      stderr.trim()
    };
    // clap exits 2 on unknown flags, which is also how an outdated remote binary answers.
    let outdated =
      code == Some(2) || stderr.contains("unexpected argument") || stderr.contains("unrecognized");
    let flag = opt.flag;
    let hint = if outdated {
      format!("; the remote bbb binary does not support {flag} yet, update it first")
    } else {
      String::new()
    };
    Err(Error::Remote(format!(
      "remote `bbb {flag}` failed (exit {}{hint}): {detail}",
      code.map_or_else(|| "?".to_string(), |c| c.to_string())
    )))
  })
}

/// Encodes a PowerShell script as UTF-16LE Base64 for `-EncodedCommand`.
#[cfg(windows)]
pub(crate) fn ps_encoded_cmd(script: &str) -> String {
  const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  let utf16_byte_li: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
  let mut out = String::with_capacity(utf16_byte_li.len().div_ceil(3) * 4);
  for chunk in utf16_byte_li.chunks(3) {
    let b0 = u32::from(chunk[0]);
    let b1 = u32::from(*chunk.get(1).unwrap_or(&0));
    let b2 = u32::from(*chunk.get(2).unwrap_or(&0));
    let n = (b0 << 16) | (b1 << 8) | b2;
    out.push(char::from(TBL[((n >> 18) & 0x3F) as usize]));
    out.push(char::from(TBL[((n >> 12) & 0x3F) as usize]));
    out.push(if chunk.len() > 1 {
      char::from(TBL[((n >> 6) & 0x3F) as usize])
    } else {
      '='
    });
    out.push(if chunk.len() > 2 {
      char::from(TBL[(n & 0x3F) as usize])
    } else {
      '='
    });
  }
  out
}

/// Runs the `bbb` command-line entrypoint and returns the process exit code.
pub fn run_cli() -> i32 {
  let Some(matched) = clap_args::parse!(build_cli) else {
    return 0;
  };
  let mode = match parse_matches(&matched) {
    Ok(m) => m,
    Err(err) => {
      eprintln!("bbb: {err}");
      return 2;
    }
  };

  // Client modes write rendered terminal bytes, MPCTL1 frames, or machine-readable reports to
  // stdout. `log_init` appends to stdout, so any record (and `RUST_LOG=debug` is common) would
  // land in the middle of the screen and desynchronise the cursor from the rendered frame.
  // The daemon's stdio is detached to /dev/null, so only it keeps logging enabled.
  if !matches!(&mode, CliMode::Daemon { .. }) {
    set_max_level(LevelFilter::Off);
  }

  let res = match mode {
    CliMode::Daemon {
      sock,
      port_cnt,
      daemon_idle_sec,
    } => {
      let sock_path = default_sock_path(sock.as_deref());
      Runtime::new()
        .map_err(Error::from)
        .and_then(|rt| {
          rt.block_on(run_daemon(
            DaemonCfg {
              sock_path,
              port_cnt,
              daemon_idle_sec,
              loopback_ip: None,
            },
            None,
          ))
        })
        .map(|()| 0)
    }
    CliMode::ServeSession {
      sock,
      port_cnt,
      daemon_idle_sec,
    } => run_serve_session_stdio(sock, port_cnt, daemon_idle_sec).map(|()| 0),
    CliMode::Status {
      user,
      host,
      ssh_port,
      identity_opt,
      host_key_policy,
      remote_bin,
      sock,
      json,
    } => run_status(StatusOpt {
      user,
      host,
      ssh_port,
      identity_opt,
      host_key_policy,
      remote_bin,
      sock,
      json,
    })
    .map(|()| 0),
    CliMode::Restart {
      user,
      host,
      ssh_port,
      identity_opt,
      host_key_policy,
      remote_bin,
      sock,
      port_cnt,
      daemon_idle_sec,
    } => run_restart(RestartOpt {
      user,
      host,
      ssh_port,
      identity_opt,
      host_key_policy,
      remote_bin,
      sock,
      port_cnt,
      daemon_idle_sec,
    })
    .map(|()| 0),
    CliMode::Ls { sock, json } => run_list(sock, json).map(|()| 0),
    CliMode::KillSession { sock, uuid } => run_kill(sock, uuid).map(|()| 0),
    CliMode::AttachSession {
      sock,
      uuid,
      predict,
    } => run_attach(sock, uuid, predict),
    CliMode::Direct {
      addr,
      uuid,
      tcp_only,
      predict,
      force_tty,
      disable_tty,
      cmd_li,
    } => run_direct_client(DirectClientOpt {
      addr,
      uuid,
      tcp_only,
      predict,
      force_tty,
      disable_tty,
      cmd_li,
    }),
    CliMode::Ssh {
      user,
      host,
      ssh_port,
      identity_opt,
      host_key_policy,
      remote_bin,
      port_cnt,
      tcp_only,
      timeout_sec,
      daemon_idle_sec,
      predict,
      sock,
      force_tty,
      disable_tty,
      cmd_li,
    } => run_ssh_client(SshClientOpt {
      user,
      host,
      ssh_port,
      identity_opt,
      host_key_policy,
      auth_cfg: SshAuthConfig::default(),
      remote_bin,
      sock,
      daemon_idle_sec,
      port_cnt,
      tcp_only,
      timeout_sec,
      predict,
      force_tty,
      disable_tty,
      cmd_li,
    }),
  };

  match res {
    Ok(code) => code,
    Err(err) => {
      eprintln!("bbb: {err}");
      1
    }
  }
}
