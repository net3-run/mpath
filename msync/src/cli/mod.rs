mod parse;
mod spec;

use std::{
  fmt,
  net::{IpAddr, SocketAddr},
  path::PathBuf,
};

use autozstd::Level;
use clap_args::clap::{Arg, ArgAction, Command, value_parser};
use mpath_cc::CongestionMode;
use mpath_ssh::HostKeyPolicy;
pub use parse::parse_match;

use crate::{
  error::{Error, Result},
  proto::ConflictPolicy,
};

/// Attaches `msync` subcommands, rsync positional `<SRC> <DST>`, and shared flags
/// onto a `clap_args` root `Command`.
#[must_use]
pub fn build_cli(cmd: Command) -> Command {
  spec::build_cli(cmd)
    .subcommand(probe_cmd())
    .subcommand(client_stdio_cmd())
}

fn probe_cmd() -> Command {
  Command::new("probe").about("Classify local NAT posture and print a JSON profile")
}

fn client_stdio_cmd() -> Command {
  Command::new("client-stdio")
    .about(
      "Run the sync client over MPCTL1 on stdin/stdout (external coordinator bridges the peer)",
    )
    .arg(
      Arg::new("src")
        .value_name("SRC_DIR_OR_FILE")
        .required(true)
        .help("Local source directory or file"),
    )
    .arg(
      Arg::new("remote-path")
        .value_name("REMOTE_PATH")
        .required(true)
        .help("Server-side sync root path"),
    )
    .arg(
      Arg::new("peer-ip")
        .long("peer-ip")
        .value_name("IP")
        .value_parser(value_parser!(IpAddr))
        .help("Peer public IP used for direct UDP/TCP punch endpoints"),
    )
    .arg(
      Arg::new("pull")
        .long("pull")
        .action(ArgAction::SetTrue)
        .help("Pull from the peer instead of pushing"),
    )
}

pub(super) const DEFAULT_LISTEN: &str = "0.0.0.0:60000";
pub(super) const DEFAULT_PORT_STR: &str = "4";
pub(super) const DEFAULT_TCP_CONN_STR: &str = "3";
pub(super) const DEFAULT_WORKER_STR: &str = "0";
pub(super) const DEFAULT_STALL_TIMEOUT_STR: &str = "60";
pub(super) const DEFAULT_REMOTE_BIN: &str = "msync";

/// Compression strategy selected on the CLI.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompressMode {
  #[default]
  Auto,
  Off,
  UltraFast,
  SuperFast,
  Fastest,
  Fast,
  Balanced,
  Strong,
  High,
}

impl CompressMode {
  /// Parses `--compress` flag text.
  pub fn parse_str(value: &str) -> Result<Self> {
    match value {
      "auto" => Ok(Self::Auto),
      "off" => Ok(Self::Off),
      "ultrafast" => Ok(Self::UltraFast),
      "superfast" => Ok(Self::SuperFast),
      "fastest" => Ok(Self::Fastest),
      "fast" => Ok(Self::Fast),
      "balanced" => Ok(Self::Balanced),
      "strong" => Ok(Self::Strong),
      "high" => Ok(Self::High),
      other => Err(Error::InvalidArg(format!("unknown compress mode: {other}"))),
    }
  }

  /// Maps to `SyncConfig::compression_level` (`None` uses adaptive passthrough).
  #[must_use]
  pub const fn to_level(self) -> Option<Level> {
    match self {
      Self::Auto | Self::Off => None,
      Self::UltraFast => Some(Level::UltraFast),
      Self::SuperFast => Some(Level::SuperFast),
      Self::Fastest => Some(Level::Fastest),
      Self::Fast => Some(Level::Fast),
      Self::Balanced => Some(Level::Balanced),
      Self::Strong => Some(Level::Strong),
      Self::High => Some(Level::High),
    }
  }

  /// Returns `true` when `--compress off` explicitly disables compression.
  #[must_use]
  pub const fn is_disabled(self) -> bool {
    matches!(self, Self::Off)
  }
}

/// Shared options accepted across `msync` subcommands and rsync mode.
#[derive(Clone, PartialEq, Eq)]
pub struct CommonOpt {
  pub port_cnt: usize,
  pub tcp_conn_cnt: usize,
  pub worker_cnt: usize,
  pub pin_cpu: bool,
  pub cc_mode: CongestionMode,
  pub compress: CompressMode,
  pub subdir: Option<String>,
  pub respect_gitignore: bool,
  pub ignore_file: Option<PathBuf>,
  pub exclude_li: Vec<String>,
  pub delete: bool,
  pub dry_run: bool,
  pub verbose: bool,
  pub quiet: bool,
  pub progress: bool,
  pub stall_timeout_secs: u64,
  pub conflict: ConflictPolicy,
  pub watch: bool,
  pub secret: Option<String>,
  pub secret_ro: bool,
  pub secret_file: Option<PathBuf>,
  pub insecure_dev_secret: bool,
  pub json: bool,
}

impl fmt::Debug for CommonOpt {
  fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    f.debug_struct("CommonOpt")
      .field("port_cnt", &self.port_cnt)
      .field("tcp_conn_cnt", &self.tcp_conn_cnt)
      .field("worker_cnt", &self.worker_cnt)
      .field("pin_cpu", &self.pin_cpu)
      .field("cc_mode", &self.cc_mode)
      .field("compress", &self.compress)
      .field("subdir", &self.subdir)
      .field("respect_gitignore", &self.respect_gitignore)
      .field("ignore_file", &self.ignore_file)
      .field("exclude_li", &self.exclude_li)
      .field("delete", &self.delete)
      .field("dry_run", &self.dry_run)
      .field("verbose", &self.verbose)
      .field("quiet", &self.quiet)
      .field("progress", &self.progress)
      .field("stall_timeout_secs", &self.stall_timeout_secs)
      .field("conflict", &self.conflict)
      .field("watch", &self.watch)
      .field("has_secret", &self.secret.is_some())
      .field("secret_ro", &self.secret_ro)
      .field("secret_file", &self.secret_file)
      .field("insecure_dev_secret", &self.insecure_dev_secret)
      .field("json", &self.json)
      .finish()
  }
}

/// Options for `msync serve`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServeOpt {
  pub dir: PathBuf,
  pub listen: SocketAddr,
  pub max_session_cnt: Option<u64>,
  pub common: CommonOpt,
}

/// Options for `msync push`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushOpt {
  pub src: PathBuf,
  pub peer: String,
  pub common: CommonOpt,
}

/// Options for `msync pull`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullOpt {
  pub peer: String,
  pub dst: PathBuf,
  pub common: CommonOpt,
}

/// Options for `msync sync`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncOpt {
  pub local_dir: PathBuf,
  pub peer: String,
  pub common: CommonOpt,
}

/// Options for rsync-style SSH control-plane transfers (`msync [OPTS] <SRC> <DST>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshTransferOpt {
  pub src: String,
  pub dst: String,
  pub push: bool,
  pub ssh_port: Option<u16>,
  pub identity_li: Vec<PathBuf>,
  pub remote_bin: String,
  pub host_key_policy: HostKeyPolicy,
  pub tcp_only: bool,
  pub common: CommonOpt,
}

/// Options for `msync --server` SSH stdio control receiver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerOpt {
  pub dir: Option<PathBuf>,
  pub common: CommonOpt,
}

/// Options for `msync probe` NAT/interface profile output.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbeOpt {
  pub common: CommonOpt,
}

/// Options for `msync client-stdio`, driven by an external coordinator over stdio.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClientStdioOpt {
  pub src: PathBuf,
  pub remote_path: String,
  pub peer_ip: Option<IpAddr>,
  pub pull: bool,
  pub tcp_only: bool,
  pub common: CommonOpt,
}

/// Parsed CLI command ready for execution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandOpt {
  Serve(ServeOpt),
  Push(PushOpt),
  Pull(PullOpt),
  Sync(SyncOpt),
  SshTransfer(SshTransferOpt),
  Server(ServerOpt),
  Probe(ProbeOpt),
  ClientStdio(ClientStdioOpt),
}
