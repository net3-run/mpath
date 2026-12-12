# Overdracht via het afstandsbedieningsvlak

`mpath-ssh` implementeert de SSHv2-protocolstack rechtstreeks op de asynchrone `hio`-runtime, zonder afhankelijkheid van externe `ssh`-subprocessen of `tokio`. Het kan de server op afstand opstarten en [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) besturingssignalen via standaardinvoer en -uitvoer doorgeven.

Ondersteunt `curve25519-sha256` sleuteluitwisseling, geauthenticeerde encryptie met `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` en `aes128-gcm@openssh.com`, OpenSSH-configuratie en hostvalidatie via `known_hosts`, evenals `ssh-agent`, sleutelbestanden en wachtwoordauthenticatie.

## Gebruik en interfaces

```rust
//! Demonstreert het parsen van een remote doel, het lezen van OpenSSH-configuratieregels, het escapen van remote commando's en het initialiseren van `SshTarget`.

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

### Parsen van remote doelen

`parse_remote_spec` parseert de formaten `user@host:path`, `[ipv6]:path` en `ssh://`. `SshTarget` combineert `~/.ssh/config` (met `ProxyJump` en `RequestTTY`) en command-line-overrides om het uiteindelijke verbindingsdoel te bepalen.

### SSH-client en uitvoeringskanaal

`SshClient` voltooit de transportonderhandeling via asynchrone TCP-streams van `hio` en ondersteunt sleutelbestanden, `ssh-agent` of wachtwoordauthenticatie (de `Debug`-output van `SshAuthConfig` is volledig gemaskeerd; bij het vernietigen van de sessie worden het AEAD-, `Poly1305`- en `PadRng`-sleutelmateriaal gewist).

`SshExecChannel` opent een remote uitvoeringskanaal op één enkele verbinding en leest en schrijft per bytevenster bidirectioneel naar de standaardstreams; ondersteunt iteratieve multi-hop `ProxyJump` (max. diepte 8) en actieve KEX-sleutelrotatie door de client, getriggerd door het aantal verzonden bytes of de duur. Bij strict-KEX wordt het sequencenummer gereset en worden wachtende taken opgewekt. Met de `test-util`-feature kunnen herbruikbare `MockSshServer`-teststubs worden geëxporteerd.

### Besturingskanaal

- `SshControlChannel`: richt een `ControlChannel` op een reeds geauthenticeerde `SshExecChannel` in, leest het `MPCTL1\n`-voorvoegselframe en verzendt en ontvangt [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-besturingsberichten met een lengtevoorvoegsel; als het remote systeem het uitvoerbare bestand mist (exitcode 127), wordt een foutmelding met installatie-instructies geretourneerd.
- `StdioControlChannel`: serverimplementatie die via een standaardinvoer- en -uitvoerpijp [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-besturingsberichten met een 4-byte big-endian lengtevoorvoegsel verzendt en ontvangt.

### Beleid voor host-sleutels

`HostKeyPolicy` regelt het handtekeninggedrag van `~/.ssh/known_hosts`: `Strict` voor strikte matching, `AcceptNew` voor vertrouwen en opslaan bij eerste gebruik, en `Insecure` om de verificatie over te slaan.
