# Remote Control-Plane Transport

`mpath-ssh` implements the SSHv2 protocol stack directly on the `hio` async runtime, without relying on external `ssh` subprocesses or `tokio`. It can spawn a remote server and pass [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) control signaling over standard input/output.

Supports `curve25519-sha256` key exchange, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com`, and `aes128-gcm@openssh.com` authenticated encryption, OpenSSH configuration and `known_hosts` host verification, as well as `ssh-agent`, key-file, and password authentication.

## Usage and Interface

```rust
//! Demonstrates parsing a remote target, reading OpenSSH configuration rules, escaping a remote command, and initializing `SshTarget`.

use mpath_ssh::{
  HostKeyPolicy, RemoteSpec, SshAuthConfig, SshTarget, parse_remote_spec, parse_ssh_config,
  shell_quote,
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

  let _auth = SshAuthConfig::default();
  let remote_cmd = format!(
    "{} --server --dir {}",
    shell_quote("msync"),
    shell_quote(&path)
  );
  println!("target={} remote_cmd={}", target.hostname, remote_cmd);
  aok::OK
}
```

### Remote Target Resolution

`parse_remote_spec` parses `user@host:path`, `[ipv6]:path`, and `ssh://` forms. `SshTarget` combines `~/.ssh/config` (including `ProxyJump` and `RequestTTY`) with command-line override parameters to produce the final connection target.

### SSH Client and Execution Channel

`SshClient` completes transport-level handshakes over `hio` async TCP streams and supports key-file, `ssh-agent`, or password authentication (`SshAuthConfig`'s `Debug` output is fully redacted; AEAD, `Poly1305`, and `PadRng` key material is zeroed on session teardown).

`SshExecChannel` opens a remote execution channel over a single connection and performs bidirectional reads/writes on standard streams using a byte window; supports iterative multi-hop `ProxyJump` (depth limit 8) and client-initiated KEX key rotation triggered by transferred bytes or elapsed time, with sequence-number reset and waking of pending tasks under strict-KEX. Enabling the `test-util` feature exports a reusable `MockSshServer` test double.

### Control Channel

- `SshControlChannel`: establishes a `ControlChannel` over an authenticated `SshExecChannel`, reads the `MPCTL1\n` preamble frame, and sends/receives length-prefixed [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) control messages; returns an installation-hint error when the remote executable is missing (exit code 127).
- `StdioControlChannel`: server-side implementation that sends/receives [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) control messages with a 4-byte big-endian length prefix over standard input/output pipes.

### Host Key Policy

`HostKeyPolicy` controls the key-verification behavior against `~/.ssh/known_hosts`: `Strict` for exact match, `AcceptNew` to trust-on-first-use and write, and `Insecure` to skip verification.
