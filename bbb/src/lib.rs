#![cfg_attr(docsrs, feature(doc_cfg))]

//! Cross-platform multipath weak-network terminal and command runner (`bbb`).

pub mod batch;
pub mod cli;
pub mod client;
pub mod daemon;
mod error;
pub mod exec;
pub mod ipc;
pub mod proto;
pub mod pty;
pub mod reconnect;
pub mod restart;
pub mod serve_session;
pub mod status;
mod tty;

use cli::{CliMode, build_cli, parse_matches};
use client::{DirectClientOpt, SshClientOpt, run_direct_client, run_ssh_client};
use daemon::{DaemonCfg, run_daemon};
pub use error::{Error, Result};
use ipc::default_sock_path;
use log::{LevelFilter, set_max_level};
use mpath_ssh::SshAuthConfig;
use qio::Runtime;
use restart::{RestartOpt, run_restart};
use serve_session::run_serve_session_stdio;
use status::{StatusOpt, run_status};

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
      heartbeat_sec: _,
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
    CliMode::Direct {
      addr,
      uuid,
      tcp_only,
      timeout_sec: _,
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
