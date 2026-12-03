use std::path::PathBuf;

use clap_args::clap::{Arg, ArgAction, Command, value_parser};

use super::{
  DEFAULT_LISTEN, DEFAULT_PORT_STR, DEFAULT_REMOTE_BIN, DEFAULT_STALL_TIMEOUT_STR,
  DEFAULT_TCP_CONN_STR, DEFAULT_WORKER_STR,
};
use crate::engine::{MAX_TCP_CONN_CNT, MAX_UDP_PORT_CNT};

/// Attaches `msync` subcommands, rsync positional `<SRC> <DST>`, and shared flags
/// onto a `clap_args` root `Command`.
#[must_use]
pub fn build_cli(cmd: Command) -> Command {
  let cmd = cmd.mut_arg("version", |a| a.short('V'));

  let serve_cmd = Command::new("serve")
    .about("Serve a directory over multi-port multipath UDP")
    .arg(
      Arg::new("dir")
        .value_name("DIR")
        .required(true)
        .help("Root directory to serve"),
    )
    .arg(
      Arg::new("listen")
        .long("listen")
        .value_name("IP:PORT")
        .default_value(DEFAULT_LISTEN)
        .help("Base UDP listen address"),
    )
    .arg(
      Arg::new("once")
        .long("once")
        .action(ArgAction::SetTrue)
        .help("Exit after serving one session"),
    )
    .arg(
      Arg::new("max-sessions")
        .long("max-sessions")
        .value_name("N")
        .value_parser(value_parser!(u64))
        .help("Exit after serving N sessions"),
    );

  let push_cmd = Command::new("push")
    .about("Push a directory or single file to a remote UDP server")
    .arg(
      Arg::new("src")
        .value_name("SRC_DIR_OR_FILE")
        .required(true)
        .help("Local source directory or file"),
    )
    .arg(
      Arg::new("peer")
        .value_name("PEER_ADDR")
        .required(true)
        .help("Remote server base address (IP:PORT or HOST:PORT)"),
    )
    .arg(
      Arg::new("remote-subdir")
        .value_name("REMOTE_SUBDIR")
        .required(false)
        .help("Optional remote subdirectory scope"),
    );

  let pull_cmd = Command::new("pull")
    .about("Pull files from a remote UDP server into a local directory")
    .arg(
      Arg::new("peer")
        .value_name("PEER_ADDR")
        .required(true)
        .help("Remote server base address (IP:PORT or HOST:PORT)"),
    )
    .arg(
      Arg::new("dst")
        .value_name("DST_DIR")
        .required(true)
        .help("Local destination directory"),
    )
    .arg(
      Arg::new("remote-subdir")
        .value_name("REMOTE_SUBDIR")
        .required(false)
        .help("Optional remote subdirectory scope"),
    );

  let sync_cmd = Command::new("sync")
    .about("Bidirectionally sync a local directory with a remote UDP server")
    .arg(
      Arg::new("local-dir")
        .value_name("LOCAL_DIR")
        .required(true)
        .help("Local directory to sync"),
    )
    .arg(
      Arg::new("peer")
        .value_name("PEER_ADDR")
        .required(true)
        .help("Remote server base address (IP:PORT or HOST:PORT)"),
    );

  add_shared_arg(cmd)
    .about("High-speed incremental multipath sync tool (rsync-compatible over SSH + UDP)")
    .subcommand_required(false)
    .arg(
      Arg::new("src")
        .value_name("SRC")
        .required(false)
        .help("Source directory/file or [user@]host:path"),
    )
    .arg(
      Arg::new("dst")
        .value_name("DST")
        .required(false)
        .help("Destination directory or [user@]host:path"),
    )
    .arg(
      Arg::new("server")
        .long("server")
        .action(ArgAction::SetTrue)
        .hide(true)
        .help("Run internal SSH stdio control receiver"),
    )
    .arg(
      Arg::new("dir")
        .long("dir")
        .value_name("DIR")
        .value_parser(value_parser!(PathBuf))
        .hide(true)
        .help("Target directory for --server"),
    )
    .subcommand(serve_cmd)
    .subcommand(push_cmd)
    .subcommand(pull_cmd)
    .subcommand(sync_cmd)
}

fn add_shared_arg(cmd: Command) -> Command {
  cmd
    .arg(
      Arg::new("archive")
        .short('a')
        .long("archive")
        .global(true)
        .action(ArgAction::SetTrue)
        .help("Archive sync preset (recursive metadata sync, rsync compatibility)"),
    )
    .arg(
      Arg::new("recursive")
        .short('r')
        .long("recursive")
        .global(true)
        .action(ArgAction::SetTrue)
        .help("Recurse into directories (enabled by default; rsync compatibility)"),
    )
    .arg(
      Arg::new("zstd-flag")
        .short('z')
        .global(true)
        .action(ArgAction::SetTrue)
        .help("Enable zstd compression (rsync -z preset)"),
    )
    .arg(
      Arg::new("verbose")
        .short('v')
        .long("verbose")
        .global(true)
        .action(ArgAction::SetTrue)
        .help("Verbose transfer summary"),
    )
    .arg(
      Arg::new("quiet")
        .short('q')
        .long("quiet")
        .global(true)
        .action(ArgAction::SetTrue)
        .help("Suppress non-error output"),
    )
    .arg(
      Arg::new("progress")
        .short('P')
        .long("progress")
        .global(true)
        .action(ArgAction::SetTrue)
        .help("Show transfer progress telemetry"),
    )
    .arg(
      Arg::new("stall-timeout")
        .long("stall-timeout")
        .global(true)
        .value_name("SECS")
        .default_value(DEFAULT_STALL_TIMEOUT_STR)
        .value_parser(value_parser!(u64))
        .help(
          "Abort transfer if no incremental bytes arrive or flush within SECS seconds (0 disables)",
        ),
    )
    .arg(
      Arg::new("dry-run")
        .short('n')
        .long("dry-run")
        .global(true)
        .action(ArgAction::SetTrue)
        .help("Perform a trial run with no filesystem changes"),
    )
    .arg(
      Arg::new("exclude")
        .long("exclude")
        .global(true)
        .value_name("PATTERN")
        .action(ArgAction::Append)
        .help("Exclude files matching glob pattern (repeatable)"),
    )
    .arg(
      Arg::new("ssh-port")
        .short('p')
        .long("ssh-port")
        .global(true)
        .value_name("PORT")
        .value_parser(value_parser!(u16))
        .help("SSH TCP port override"),
    )
    .arg(
      Arg::new("identity")
        .short('i')
        .long("identity")
        .global(true)
        .value_name("KEY_PATH")
        .value_parser(value_parser!(PathBuf))
        .action(ArgAction::Append)
        .help("SSH private key path (repeatable)"),
    )
    .arg(
      Arg::new("remote-bin")
        .long("remote-bin")
        .global(true)
        .value_name("BIN")
        .default_value(DEFAULT_REMOTE_BIN)
        .help("Remote msync binary path invoked over SSH"),
    )
    .arg(
      Arg::new("strict-host-key")
        .long("strict-host-key")
        .global(true)
        .value_name("POLICY")
        .default_value("accept-new")
        .value_parser(["accept-new", "strict", "insecure"])
        .help("SSH host key verification policy"),
    )
    .arg(
      Arg::new("tcp-only")
        .long("tcp-only")
        .global(true)
        .action(ArgAction::SetTrue)
        .help("Force SSH multipath TCP fallback instead of UDP hole punching"),
    )
    .arg(
      Arg::new("ports")
        .long("ports")
        .global(true)
        .value_name("N")
        .default_value(DEFAULT_PORT_STR)
        .value_parser(value_parser!(usize))
        .help(format!(
          "Number of UDP ports to aggregate (1..={MAX_UDP_PORT_CNT})"
        )),
    )
    .arg(
      Arg::new("tcp-conns")
        .long("tcp-conns")
        .global(true)
        .value_name("N")
        .default_value(DEFAULT_TCP_CONN_STR)
        .value_parser(value_parser!(usize))
        .help(format!(
          "Number of parallel TCP fallback connections (1..={MAX_TCP_CONN_CNT})"
        )),
    )
    .arg(
      Arg::new("workers")
        .long("workers")
        .global(true)
        .value_name("N")
        .default_value(DEFAULT_WORKER_STR)
        .value_parser(value_parser!(usize))
        .help("Compute worker thread count (0 = auto)"),
    )
    .arg(
      Arg::new("no-pin")
        .long("no-pin")
        .global(true)
        .action(ArgAction::SetTrue)
        .help("Disable CPU affinity pinning"),
    )
    .arg(
      Arg::new("cc")
        .long("cc")
        .global(true)
        .value_name("MODE")
        .default_value("highspeed")
        .value_parser(["highspeed", "smooth", "balanced"])
        .help("Congestion control mode"),
    )
    .arg(
      Arg::new("compress")
        .long("compress")
        .global(true)
        .value_name("LEVEL")
        .default_value("auto")
        .value_parser([
          "auto",
          "off",
          "ultrafast",
          "superfast",
          "fastest",
          "fast",
          "balanced",
          "strong",
          "high",
        ])
        .help("Zstd compression preset"),
    )
    .arg(
      Arg::new("subdir")
        .long("subdir")
        .global(true)
        .value_name("PATH")
        .help("Restrict sync to relative subdirectory"),
    )
    .arg(
      Arg::new("no-gitignore")
        .long("no-gitignore")
        .global(true)
        .action(ArgAction::SetTrue)
        .help("Do not filter files using .gitignore"),
    )
    .arg(
      Arg::new("ignore-file")
        .long("ignore-file")
        .global(true)
        .value_name("PATH")
        .value_parser(value_parser!(PathBuf))
        .help("Custom ignore rule file"),
    )
    .arg(
      Arg::new("delete")
        .long("delete")
        .global(true)
        .action(ArgAction::SetTrue)
        .help("Propagate deletions to peer"),
    )
    .arg(
      Arg::new("conflict")
        .long("conflict")
        .global(true)
        .value_name("POLICY")
        .default_value("newest")
        .value_parser(["newest", "keep-both"])
        .help("Conflict resolution policy"),
    )
    .arg(
      Arg::new("watch")
        .long("watch")
        .global(true)
        .action(ArgAction::SetTrue)
        .help("Watch for incremental changes"),
    )
    .arg(
      Arg::new("secret")
        .long("secret")
        .global(true)
        .value_name("TEXT")
        .help("Shared secret for direct UDP authentication"),
    )
    .arg(
      Arg::new("secret-ro")
        .long("secret-ro")
        .global(true)
        .action(ArgAction::SetTrue)
        .help("Authenticate in read-only mode"),
    )
    .arg(
      Arg::new("secret-file")
        .long("secret-file")
        .global(true)
        .value_name("PATH")
        .value_parser(value_parser!(PathBuf))
        .help("Read shared secret from file"),
    )
    .arg(
      Arg::new("insecure-dev-secret")
        .long("insecure-dev-secret")
        .global(true)
        .action(ArgAction::SetTrue)
        .help("Allow the built-in development secret (never use in production)"),
    )
    .arg(
      Arg::new("json")
        .long("json")
        .global(true)
        .action(ArgAction::SetTrue)
        .help("Print machine-readable JSON telemetry"),
    )
}
