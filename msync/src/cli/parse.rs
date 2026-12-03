use std::{
  net::{IpAddr, SocketAddr},
  path::PathBuf,
};

use clap_args::clap::ArgMatches;
use mpath_cc::CongestionMode;
use mpath_ssh::{HostKeyPolicy, RemoteSpec, parse_remote_spec};

use super::{
  ClientStdioOpt, CommandOpt, CommonOpt, CompressMode, DEFAULT_LISTEN, DEFAULT_REMOTE_BIN,
  ProbeOpt, PullOpt, PushOpt, ServeOpt, ServerOpt, SshTransferOpt, SyncOpt,
};
use crate::{
  engine::{
    DEFAULT_STALL_TIMEOUT_SECS, DEFAULT_TCP_CONN_CNT, DEFAULT_UDP_PORT_CNT, MAX_TCP_CONN_CNT,
    MAX_UDP_PORT_CNT,
  },
  error::{Error, Result},
  proto::ConflictPolicy,
};

/// Converts parsed `clap` matches into a typed [`CommandOpt`].
pub fn parse_match(matched: &ArgMatches) -> Result<CommandOpt> {
  if let Some((name, sub)) = matched.subcommand() {
    return match name {
      "serve" => {
        let common = parse_common(sub, None)?;
        let dir = required_path(sub, "dir")?;
        let listen_str = sub
          .get_one::<String>("listen")
          .map(String::as_str)
          .unwrap_or(DEFAULT_LISTEN);
        let listen: SocketAddr = listen_str.parse()?;
        let once = sub.get_flag("once");
        let max_session_cnt = match sub.get_one::<u64>("max-sessions").copied() {
          Some(0) => return Err(Error::InvalidArg("--max-sessions must be >= 1".to_owned())),
          Some(n) => Some(n),
          None if once => Some(1),
          None => None,
        };
        Ok(CommandOpt::Serve(ServeOpt {
          dir,
          listen,
          max_session_cnt,
          common,
        }))
      }
      "push" => {
        let positional_sub = sub.get_one::<String>("remote-subdir").cloned();
        let common = parse_common(sub, positional_sub)?;
        let src = required_path(sub, "src")?;
        let peer = required_string(sub, "peer")?;
        Ok(CommandOpt::Push(PushOpt { src, peer, common }))
      }
      "pull" => {
        let positional_sub = sub.get_one::<String>("remote-subdir").cloned();
        let common = parse_common(sub, positional_sub)?;
        let peer = required_string(sub, "peer")?;
        let dst = required_path(sub, "dst")?;
        Ok(CommandOpt::Pull(PullOpt { peer, dst, common }))
      }
      "sync" => {
        let common = parse_common(sub, None)?;
        let local_dir = required_path(sub, "local-dir")?;
        let peer = required_string(sub, "peer")?;
        Ok(CommandOpt::Sync(SyncOpt {
          local_dir,
          peer,
          common,
        }))
      }
      "probe" => Ok(CommandOpt::Probe(ProbeOpt {
        common: parse_common(sub, None)?,
      })),
      "client-stdio" => Ok(CommandOpt::ClientStdio(ClientStdioOpt {
        src: required_path(sub, "src")?,
        remote_path: required_string(sub, "remote-path")?,
        peer_ip: sub.get_one::<IpAddr>("peer-ip").copied(),
        pull: sub.get_flag("pull"),
        tcp_only: sub.get_flag("tcp-only"),
        common: parse_common(sub, None)?,
      })),
      other => Err(Error::InvalidArg(format!("unknown subcommand: {other}"))),
    };
  }

  let common = parse_common(matched, None)?;
  if matched.get_flag("server") {
    let dir = matched
      .get_one::<PathBuf>("dir")
      .cloned()
      .or_else(|| matched.get_one::<String>("src").map(PathBuf::from));
    return Ok(CommandOpt::Server(ServerOpt { dir, common }));
  }

  let Some(src) = matched.get_one::<String>("src").cloned() else {
    return Err(Error::MissingSubcommand);
  };
  let Some(dst) = matched.get_one::<String>("dst").cloned() else {
    return Err(Error::InvalidArg(
      "missing destination argument DST; run --help for usage".to_owned(),
    ));
  };

  let src_spec = parse_remote_spec(&src);
  let dst_spec = parse_remote_spec(&dst);
  let push = match (&src_spec, &dst_spec) {
    (RemoteSpec::Local(_), RemoteSpec::Remote { .. }) => true,
    (RemoteSpec::Remote { .. }, RemoteSpec::Local(_)) => false,
    (RemoteSpec::Remote { .. }, RemoteSpec::Remote { .. }) => {
      return Err(Error::InvalidArg(
        "remote-to-remote transfer is not supported; run from one side or specify one local path"
          .to_owned(),
      ));
    }
    (RemoteSpec::Local(_), RemoteSpec::Local(_)) => {
      return Err(Error::InvalidArg(
        "either SRC or DST must be a remote [user@]host:path (or use `push`/`pull`/`sync` for direct UDP)"
          .to_owned(),
      ));
    }
  };

  let ssh_port = matched.get_one::<u16>("ssh-port").copied();
  let identity_li = matched
    .get_many::<PathBuf>("identity")
    .map(|val_li| val_li.cloned().collect())
    .unwrap_or_default();
  let remote_bin = matched
    .get_one::<String>("remote-bin")
    .cloned()
    .unwrap_or_else(|| DEFAULT_REMOTE_BIN.to_owned());
  let host_key_policy = parse_host_key(
    matched
      .get_one::<String>("strict-host-key")
      .map(String::as_str)
      .unwrap_or("accept-new"),
  )?;
  let tcp_only = matched.get_flag("tcp-only");

  Ok(CommandOpt::SshTransfer(SshTransferOpt {
    src,
    dst,
    push,
    ssh_port,
    identity_li,
    remote_bin,
    host_key_policy,
    tcp_only,
    common,
  }))
}

fn parse_common(sub: &ArgMatches, positional_subdir: Option<String>) -> Result<CommonOpt> {
  let port_cnt = sub
    .get_one::<usize>("ports")
    .copied()
    .unwrap_or(DEFAULT_UDP_PORT_CNT);
  if !(1..=MAX_UDP_PORT_CNT).contains(&port_cnt) {
    return Err(Error::InvalidArg(format!(
      "--ports must be in 1..={MAX_UDP_PORT_CNT}"
    )));
  }
  let tcp_conn_cnt = sub
    .get_one::<usize>("tcp-conns")
    .copied()
    .unwrap_or(DEFAULT_TCP_CONN_CNT);
  if !(1..=MAX_TCP_CONN_CNT).contains(&tcp_conn_cnt) {
    return Err(Error::InvalidArg(format!(
      "--tcp-conns must be in 1..={MAX_TCP_CONN_CNT}"
    )));
  }
  let worker_cnt = sub.get_one::<usize>("workers").copied().unwrap_or(0);
  let pin_cpu = !sub.get_flag("no-pin");
  let cc_mode = parse_cc(
    sub
      .get_one::<String>("cc")
      .map(String::as_str)
      .unwrap_or("highspeed"),
  )?;
  let compress_raw = sub
    .get_one::<String>("compress")
    .map(String::as_str)
    .unwrap_or("auto");
  let compress = if sub.get_flag("zstd-flag") && compress_raw == "auto" {
    CompressMode::Fast
  } else {
    CompressMode::parse_str(compress_raw)?
  };
  let flag_subdir = sub.get_one::<String>("subdir").cloned();
  let subdir = match (flag_subdir, positional_subdir) {
    (Some(a), Some(b)) if a != b => {
      return Err(Error::InvalidArg(
        "conflicting --subdir and REMOTE_SUBDIR arguments".to_owned(),
      ));
    }
    (Some(a), _) => Some(a),
    (None, Some(b)) => Some(b),
    (None, None) => None,
  };
  let exclude_li = sub
    .get_many::<String>("exclude")
    .map(|val_li| val_li.cloned().collect())
    .unwrap_or_default();
  let conflict = parse_conflict(
    sub
      .get_one::<String>("conflict")
      .map(String::as_str)
      .unwrap_or("newest"),
  )?;
  Ok(CommonOpt {
    port_cnt,
    tcp_conn_cnt,
    worker_cnt,
    pin_cpu,
    cc_mode,
    compress,
    subdir,
    respect_gitignore: !sub.get_flag("no-gitignore"),
    ignore_file: sub.get_one::<PathBuf>("ignore-file").cloned(),
    exclude_li,
    delete: sub.get_flag("delete"),
    dry_run: sub.get_flag("dry-run"),
    verbose: sub.get_flag("verbose"),
    quiet: sub.get_flag("quiet"),
    progress: sub.get_flag("progress"),
    stall_timeout_secs: sub
      .get_one::<u64>("stall-timeout")
      .copied()
      .unwrap_or(DEFAULT_STALL_TIMEOUT_SECS),
    conflict,
    watch: sub.get_flag("watch"),
    secret: sub.get_one::<String>("secret").cloned(),
    secret_ro: sub.get_flag("secret-ro"),
    secret_file: sub.get_one::<PathBuf>("secret-file").cloned(),
    insecure_dev_secret: sub.get_flag("insecure-dev-secret"),
    json: sub.get_flag("json"),
  })
}

fn parse_cc(value: &str) -> Result<CongestionMode> {
  match value {
    "highspeed" => Ok(CongestionMode::Highspeed),
    "smooth" => Ok(CongestionMode::Smooth),
    "balanced" => Ok(CongestionMode::Balanced),
    other => Err(Error::InvalidArg(format!("unknown cc mode: {other}"))),
  }
}

fn parse_conflict(value: &str) -> Result<ConflictPolicy> {
  match value {
    "newest" => Ok(ConflictPolicy::Newest),
    "keep-both" => Ok(ConflictPolicy::KeepBoth),
    other => Err(Error::InvalidArg(format!(
      "unknown conflict policy: {other}"
    ))),
  }
}

fn parse_host_key(value: &str) -> Result<HostKeyPolicy> {
  match value {
    "accept-new" => Ok(HostKeyPolicy::AcceptNew),
    "strict" => Ok(HostKeyPolicy::Strict),
    "insecure" => Ok(HostKeyPolicy::Insecure),
    other => Err(Error::InvalidArg(format!(
      "unknown --strict-host-key policy: {other}"
    ))),
  }
}

fn required_string(sub: &ArgMatches, key: &str) -> Result<String> {
  sub
    .get_one::<String>(key)
    .cloned()
    .ok_or_else(|| Error::InvalidArg(format!("missing {key}")))
}

fn required_path(sub: &ArgMatches, key: &str) -> Result<PathBuf> {
  required_string(sub, key).map(PathBuf::from)
}
