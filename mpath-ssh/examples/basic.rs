//! Demonstrates parsing a remote SSH destination, resolving OpenSSH config rules,
//! quoting remote server commands, and constructing `SshControlBootstrap`.

use mpath_ssh::{
  HostKeyPolicy, RemoteSpec, SshAuthConfig, SshControlBootstrap, SshTarget, parse_remote_spec,
  parse_ssh_config, shell_quote,
};

fn main() -> aok::Result<()> {
  let spec = parse_remote_spec("deploy@edge.example.com:/data/assets");
  let RemoteSpec::Remote {
    user,
    host,
    port,
    path,
  } = spec
  else {
    return Err(aok::anyhow!("expected remote SSH spec"));
  };

  let config_txt = "\
Host edge.example.com
  HostName 203.0.113.10
  User ops
  Port 2222
  StrictHostKeyChecking accept-new
";
  let rule_li = parse_ssh_config(config_txt);
  let target = SshTarget::resolve_with_rules(
    &host,
    user.as_deref(),
    port,
    None,
    Some(HostKeyPolicy::AcceptNew),
    &rule_li,
  );
  assert_eq!(target.user, "deploy");
  assert_eq!(target.hostname, "203.0.113.10");
  assert_eq!(target.port, 2222);

  let remote_cmd = format!(
    "{} --server --dir {}",
    shell_quote("msync"),
    shell_quote(&path)
  );
  let bootstrap =
    SshControlBootstrap::new(target, SshAuthConfig::default(), "msync".into(), remote_cmd);
  println!(
    "target={} remote_cmd={}",
    bootstrap.target.hostname, bootstrap.remote_cmd
  );
  aok::OK
}
