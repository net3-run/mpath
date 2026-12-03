use std::{net::SocketAddr, path::PathBuf};

use bbb_term::PredictMode;
use clap_args::clap::{Arg, ArgAction, ArgMatches, Command, value_parser};
use mpath_ssh::{HostKeyPolicy, RequestTty};

use crate::{Error, Result, ipc::SessionMode};

/// Top-level execution mode selected from CLI flags.
#[derive(Clone, Debug)]
pub enum CliMode {
  Daemon {
    sock: Option<PathBuf>,
    port_cnt: u16,
    daemon_idle_sec: u64,
  },
  ServeSession {
    sock: Option<PathBuf>,
    port_cnt: u16,
    daemon_idle_sec: u64,
  },
  Direct {
    addr: SocketAddr,
    uuid: [u8; 16],
    tcp_only: bool,
    predict: PredictMode,
    force_tty: bool,
    disable_tty: bool,
    cmd_li: Vec<String>,
  },
  Ssh {
    user: Option<String>,
    host: String,
    ssh_port: Option<u16>,
    identity_opt: Option<PathBuf>,
    host_key_policy: HostKeyPolicy,
    remote_bin: String,
    port_cnt: u16,
    tcp_only: bool,
    timeout_sec: u64,
    daemon_idle_sec: u64,
    predict: PredictMode,
    sock: Option<PathBuf>,
    force_tty: bool,
    disable_tty: bool,
    cmd_li: Vec<String>,
  },
  Status {
    user: Option<String>,
    host: Option<String>,
    ssh_port: Option<u16>,
    identity_opt: Option<PathBuf>,
    host_key_policy: HostKeyPolicy,
    remote_bin: String,
    sock: Option<PathBuf>,
    json: bool,
  },
  Ls {
    sock: Option<PathBuf>,
    json: bool,
  },
  KillSession {
    sock: Option<PathBuf>,
    uuid: [u8; 16],
  },
  AttachSession {
    sock: Option<PathBuf>,
    uuid: [u8; 16],
    predict: PredictMode,
  },
  Restart {
    user: Option<String>,
    host: Option<String>,
    ssh_port: Option<u16>,
    identity_opt: Option<PathBuf>,
    host_key_policy: HostKeyPolicy,
    remote_bin: String,
    sock: Option<PathBuf>,
    port_cnt: u16,
    daemon_idle_sec: u64,
  },
}

/// Builds the `bbb` CLI command definition compatible with `clap_args::parse!`.
#[must_use]
pub fn build_cli(cmd: Command) -> Command {
  cmd
    .about("Cross-platform multipath SSH-bootstrapped terminal and command runner")
    .arg(
      Arg::new("daemon")
        .long("daemon")
        .action(ArgAction::SetTrue)
        .help("Run the shared per-user multi-session daemon"),
    )
    .arg(
      Arg::new("serve-session")
        .long("serve-session")
        .action(ArgAction::SetTrue)
        .help("Bootstrap one session over MPCTL1 stdin/stdout via the per-user daemon"),
    )
    .arg(
      Arg::new("restart")
        .long("restart")
        .action(ArgAction::SetTrue)
        .conflicts_with_all([
          "daemon",
          "serve-session",
          "direct",
          "uuid",
          "tty",
          "no-tty",
          "predict",
          "tcp-only",
          "timeout",
        ])
        .help("Restart the bbb daemon: local by default, or on the given [user@]host via SSH"),
    )
    .arg(
      Arg::new("status")
        .long("status")
        .action(ArgAction::SetTrue)
        .conflicts_with_all([
          "daemon",
          "serve-session",
          "restart",
          "direct",
          "uuid",
          "tty",
          "no-tty",
          "predict",
          "tcp-only",
          "timeout",
        ])
        .help("Show running bbb processes, sessions and path state: local, or on [user@]host"),
    )
    .arg(
      Arg::new("json")
        .long("json")
        .action(ArgAction::SetTrue)
        .conflicts_with_all(["daemon", "serve-session", "restart", "direct", "uuid"])
        .help("Emit machine-readable JSON (useful with --status)"),
    )
    .arg(
      Arg::new("direct")
        .long("direct")
        .value_name("ADDR")
        .value_parser(value_parser!(SocketAddr))
        .help("Connect directly to a running daemon UDP/TCP endpoint without SSH"),
    )
    .arg(
      Arg::new("uuid")
        .long("uuid")
        .value_name("HEX")
        .help("32-character hex UUID session key paired with --direct"),
    )
    .arg(
      Arg::new("tty")
        .short('t')
        .long("tty")
        .action(ArgAction::SetTrue)
        .help("Force pseudo-terminal allocation even when a command is given"),
    )
    .arg(
      Arg::new("no-tty")
        .short('T')
        .long("no-tty")
        .action(ArgAction::SetTrue)
        .help("Disable pseudo-terminal allocation"),
    )
    .arg(
      Arg::new("port")
        .short('p')
        .long("port")
        .value_name("PORT")
        .value_parser(value_parser!(u16))
        .help("Remote SSH port"),
    )
    .arg(
      Arg::new("identity")
        .short('i')
        .long("identity")
        .value_name("PATH")
        .value_parser(value_parser!(PathBuf))
        .help("SSH private key path"),
    )
    .arg(
      Arg::new("ssh-host-key")
        .long("ssh-host-key")
        .value_name("POLICY")
        .default_value("accept-new")
        .help("SSH host key policy: strict, accept-new, no"),
    )
    .arg(
      Arg::new("remote-bin")
        .long("remote-bin")
        .value_name("BIN")
        .default_value("bbb")
        .help("Remote bbb executable invoked via SSH"),
    )
    .arg(
      Arg::new("predict")
        .long("predict")
        .value_name("MODE")
        .default_value("always")
        .help("Local echo prediction: always, adaptive, never, experimental"),
    )
    .arg(
      Arg::new("ports")
        .long("ports")
        .value_name("N")
        .default_value("4")
        .value_parser(value_parser!(u16))
        .help("Parallel UDP port lanes per address family"),
    )
    .arg(
      Arg::new("tcp-only")
        .long("tcp-only")
        .action(ArgAction::SetTrue)
        .help("Disable UDP punching and connect over shared TCP fallback"),
    )
    .arg(
      Arg::new("timeout")
        .long("timeout")
        .value_name("SEC")
        .default_value("86400")
        .value_parser(value_parser!(u64))
        .help(
          "Seconds of zero heartbeat/packet contact before cleaning up session PTY (0 disables)",
        ),
    )
    .arg(
      Arg::new("daemon-idle")
        .long("daemon-idle")
        .value_name("SEC")
        .default_value("60")
        .value_parser(value_parser!(u64))
        .help("Seconds with 0 sessions before shared daemon exits and removes socket (0 disables)"),
    )
    .arg(
      Arg::new("sock")
        .long("sock")
        .value_name("PATH")
        .value_parser(value_parser!(PathBuf))
        .help("Override daemon Unix socket path"),
    )
    .arg(
      Arg::new("ls")
        .long("ls")
        .action(ArgAction::SetTrue)
        .help("List live sessions in the local per-user daemon"),
    )
    .arg(
      Arg::new("kill")
        .long("kill")
        .value_name("ID")
        .help("Terminate one live session (32-character hex id)"),
    )
    .arg(
      Arg::new("attach")
        .long("attach")
        .value_name("ID")
        .help("Attach to a live local session and force a full-screen resync"),
    )
    .arg(
      Arg::new("target")
        .value_name("USER_HOST")
        .help("Remote target formatted as [user@]host"),
    )
    .arg(
      Arg::new("cmd")
        .value_name("CMD")
        .num_args(0..)
        .trailing_var_arg(true)
        .allow_hyphen_values(true)
        .help("Optional remote command to execute"),
    )
}

/// Converts matched arguments into [`CliMode`].
pub fn parse_matches(m: &ArgMatches) -> Result<CliMode> {
  let sock = m.get_one::<PathBuf>("sock").cloned();
  let port_cnt = m.get_one::<u16>("ports").copied().unwrap_or(4).clamp(1, 8);
  let daemon_idle_sec = m.get_one::<u64>("daemon-idle").copied().unwrap_or(60);
  let timeout_sec = m.get_one::<u64>("timeout").copied().unwrap_or(86_400);
  let tcp_only = m.get_flag("tcp-only");
  let force_tty = m.get_flag("tty");
  let disable_tty = m.get_flag("no-tty");
  if force_tty && disable_tty {
    return Err(Error::Cli(
      "cannot combine -t/--tty with -T/--no-tty".into(),
    ));
  }

  let predict = match m
    .get_one::<String>("predict")
    .map(String::as_str)
    .unwrap_or("always")
  {
    "adaptive" => PredictMode::Adaptive,
    "always" => PredictMode::Always,
    "never" => PredictMode::Never,
    "experimental" => PredictMode::Experimental,
    other => return Err(Error::Cli(format!("unknown --predict mode: {other}"))),
  };

  if m.get_flag("daemon") {
    return Ok(CliMode::Daemon {
      sock,
      port_cnt,
      daemon_idle_sec,
    });
  }
  if m.get_flag("serve-session") {
    return Ok(CliMode::ServeSession {
      sock,
      port_cnt,
      daemon_idle_sec,
    });
  }

  let cmd_li: Vec<String> = m
    .get_many::<String>("cmd")
    .map(|val_li| val_li.cloned().collect())
    .unwrap_or_default();

  if m.get_flag("ls") {
    return Ok(CliMode::Ls {
      sock,
      json: m.get_flag("json"),
    });
  }
  if let Some(raw) = m.get_one::<String>("kill") {
    return Ok(CliMode::KillSession {
      sock,
      uuid: parse_uuid_hex(raw)?,
    });
  }
  if let Some(raw) = m.get_one::<String>("attach") {
    return Ok(CliMode::AttachSession {
      sock,
      uuid: parse_uuid_hex(raw)?,
      predict,
    });
  }

  if m.get_flag("status") {
    let target = m
      .get_one::<String>("target")
      .map(|raw| parse_user_host(raw))
      .transpose()?;
    let (user, host) = match target {
      Some((user, host)) => (user, Some(host)),
      None => (None, None),
    };
    return Ok(CliMode::Status {
      user,
      host,
      ssh_port: m.get_one::<u16>("port").copied(),
      identity_opt: m.get_one::<PathBuf>("identity").cloned(),
      host_key_policy: parse_host_key_policy(m)?,
      remote_bin: parse_remote_bin(m),
      sock,
      json: m.get_flag("json"),
    });
  }

  if m.get_flag("restart") {
    if !cmd_li.is_empty() {
      return Err(Error::Cli(
        "cannot combine --restart with a remote command".into(),
      ));
    }
    let target = m
      .get_one::<String>("target")
      .map(|raw| parse_user_host(raw))
      .transpose()?;
    let (user, host) = match target {
      Some((user, host)) => (user, Some(host)),
      None => (None, None),
    };
    return Ok(CliMode::Restart {
      user,
      host,
      ssh_port: m.get_one::<u16>("port").copied(),
      identity_opt: m.get_one::<PathBuf>("identity").cloned(),
      host_key_policy: parse_host_key_policy(m)?,
      remote_bin: parse_remote_bin(m),
      sock,
      port_cnt,
      daemon_idle_sec,
    });
  }

  if let Some(&addr) = m.get_one::<SocketAddr>("direct") {
    let hex_str = m
      .get_one::<String>("uuid")
      .ok_or_else(|| Error::Cli("--direct requires --uuid <32-hex>".into()))?;
    let uuid = parse_uuid_hex(hex_str)?;
    let mut direct_cmd_li = Vec::with_capacity(cmd_li.len() + 1);
    if let Some(first) = m.get_one::<String>("target") {
      direct_cmd_li.push(first.clone());
    }
    direct_cmd_li.extend(cmd_li);
    return Ok(CliMode::Direct {
      addr,
      uuid,
      tcp_only,
      predict,
      force_tty,
      disable_tty,
      cmd_li: direct_cmd_li,
    });
  }

  let raw_target = m
    .get_one::<String>("target")
    .ok_or_else(|| Error::Cli("missing [user@]host target; run --help for usage".into()))?;
  let (user, host) = parse_user_host(raw_target)?;
  let host_key_policy = parse_host_key_policy(m)?;

  Ok(CliMode::Ssh {
    user,
    host,
    ssh_port: m.get_one::<u16>("port").copied(),
    identity_opt: m.get_one::<PathBuf>("identity").cloned(),
    host_key_policy,
    remote_bin: parse_remote_bin(m),
    port_cnt,
    tcp_only,
    timeout_sec,
    daemon_idle_sec,
    predict,
    sock,
    force_tty,
    disable_tty,
    cmd_li,
  })
}

/// Resolves SSH/Mosh-compatible PTY vs non-interactive Exec session mode.
#[must_use]
#[expect(
  clippy::too_many_arguments,
  reason = "session mode needs both tty flags, the request, and the command list"
)]
pub fn resolve_session_mode(
  force_tty: bool,
  disable_tty: bool,
  request_tty: RequestTty,
  in_is_tty: bool,
  out_is_tty: bool,
  size: (u16, u16),
  cmd_li: Vec<String>,
) -> SessionMode {
  let (col_cnt, row_cnt) = size;
  let want_pty = if force_tty || request_tty == RequestTty::Force {
    true
  } else if disable_tty || request_tty == RequestTty::No {
    false
  } else if request_tty == RequestTty::Yes {
    in_is_tty
  } else {
    // Auto mirrors OpenSSH: a remote command keeps the plain pipe unless `-t` forces a PTY,
    // so `bbb host ls` matches `ssh host ls` byte for byte (no color, no CRLF, no columns).
    cmd_li.is_empty() && in_is_tty && out_is_tty
  };
  if want_pty {
    SessionMode::Pty {
      col_cnt: col_cnt.max(1),
      row_cnt: row_cnt.max(1),
      cmd_li,
    }
  } else {
    SessionMode::Exec { cmd_li }
  }
}

/// Decodes a 32-char hex string (ignoring optional hyphens) into 16 UUID bytes.
pub fn parse_uuid_hex(raw: &str) -> Result<[u8; 16]> {
  let mut out = [0u8; 16];
  let mut it = raw.bytes().filter(|&b| b != b'-');
  for dst in &mut out {
    let hi = it
      .next()
      .ok_or_else(|| Error::Cli("invalid uuid hex length".into()))?;
    let lo = it
      .next()
      .ok_or_else(|| Error::Cli("invalid uuid hex length".into()))?;
    *dst = (hex_nibble(hi)? << 4) | hex_nibble(lo)?;
  }
  if it.next().is_some() {
    return Err(Error::Cli("invalid uuid hex length".into()));
  }
  Ok(out)
}

/// Encodes 16 UUID bytes into lowercase 32-char hex.
#[must_use]
pub fn encode_uuid_hex(uuid: &[u8; 16]) -> String {
  const HEX: &[u8; 16] = b"0123456789abcdef";
  let mut s = String::with_capacity(32);
  for &b in uuid {
    s.push(char::from(HEX[(b >> 4) as usize]));
    s.push(char::from(HEX[(b & 0x0F) as usize]));
  }
  s
}

fn hex_nibble(b: u8) -> Result<u8> {
  match b {
    b'0'..=b'9' => Ok(b - b'0'),
    b'a'..=b'f' => Ok(b - b'a' + 10),
    b'A'..=b'F' => Ok(b - b'A' + 10),
    _ => Err(Error::Cli("invalid hex digit in uuid".into())),
  }
}

fn parse_host_key_policy(m: &ArgMatches) -> Result<HostKeyPolicy> {
  let raw = m
    .get_one::<String>("ssh-host-key")
    .map(String::as_str)
    .unwrap_or("accept-new");
  HostKeyPolicy::parse_str(raw).map_err(|e| Error::Cli(e.to_string()))
}

fn parse_remote_bin(m: &ArgMatches) -> String {
  m.get_one::<String>("remote-bin")
    .cloned()
    .unwrap_or_else(|| "bbb".to_string())
}

fn parse_user_host(raw: &str) -> Result<(Option<String>, String)> {
  if raw.is_empty() {
    return Err(Error::Cli("empty ssh target".into()));
  }
  if let Some((u, h)) = raw.rsplit_once('@') {
    if u.is_empty() || h.is_empty() {
      return Err(Error::Cli(format!("invalid target '{raw}'")));
    }
    Ok((Some(u.to_string()), h.to_string()))
  } else {
    Ok((None, raw.to_string()))
  }
}
