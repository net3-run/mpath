# Pagpapadala sa remote control plane

`mpath-ssh` direktang nagpapatupad ng SSHv2 protocol stack sa `hio` asynchronous runtime, nang hindi umaasa sa panlabas na `ssh` subprocess o `tokio`. Maaari nitong simulan ang server sa remote at ipasa ang [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) control signaling sa pamamagitan ng standard input at output.

Sinusuportahan ang `curve25519-sha256` key exchange, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com`, at `aes128-gcm@openssh.com` para sa authenticated encryption, OpenSSH configuration at `known_hosts` host verification, gayundin ang `ssh-agent`, mga key file, at password authentication.

## Paggamit at mga interface

```rust
//! Nagpapakita kung paano i-parse ang remote target, basahin ang mga panuntunan sa OpenSSH configuration, i-escape ang remote command, at i-initialize ang `SshTarget`.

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

### Pag-parse ng remote target

`parse_remote_spec` nagpa-parse ng mga format na `user@host:path`, `[ipv6]:path`, at `ssh://`. Pinagsasama ng `SshTarget` ang `~/.ssh/config` (kasama ang `ProxyJump` at `RequestTTY`) at mga command-line override parameter para mabuo ang pinal na target ng koneksyon.

### SSH client at execution channel

`SshClient` nakakumpleto ng transport handshake gamit ang `hio` asynchronous TCP stream, at sinusuportahan ang key file, `ssh-agent`, o password authentication (ganap na nade-sensitize ang `Debug` output ng `SshAuthConfig`; kapag sinira ang session, nililinis ang mga key material ng AEAD, `Poly1305`, at `PadRng`).

`SshExecChannel` nagbubukas ng remote execution channel sa iisang koneksyon at nagsasagawa ng two-way read at write sa standard stream ayon sa byte window; sinusuportahan nito ang iterative multi-hop `ProxyJump` (hanggang 8 na antas ng lalim) at aktibong KEX key rotation sa client na pinapatakbo ng bilang ng byte na naipadala o tagal ng oras. Sa ilalim ng strict-KEX, nire-reset ang sequence number at ginigising ang mga naghihintay na task. Kapag naka-enable ang `test-util` feature, maaaring i-export ang reusable na `MockSshServer` test stub.

### Control channel

- `SshControlChannel`: Nagtatatag ng `ControlChannel` sa isang na-authenticate na `SshExecChannel`, nagbabasa ng `MPCTL1\n` na preamble frame, at nagpapadala at tumatanggap ng [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) control message na may length prefix; kapag wala ang executable file sa remote (exit code 127), nagbabalik ito ng error na may prompt para sa pag-install.
- `StdioControlChannel`: Implementasyon sa server side na gumagamit ng standard input at output pipe para magpadala at tumanggap ng [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) control message na may 4-byte big-endian length prefix.

### Patakaran sa host key

`HostKeyPolicy` kumokontrol sa pag-verify ng signature sa `~/.ssh/known_hosts`: `Strict` para sa mahigpit na pagtutugma, `AcceptNew` para sa unang pagtitiwala at pagsulat, at `Insecure` para laktawan ang verification.
