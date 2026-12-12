# Överföring via fjärrkontrollgränssnitt

`mpath-ssh` implementerar SSHv2-protokollstacken direkt på `hio`-asynkrona körtidsmiljön, utan beroende av externa `ssh`-underprocesser eller `tokio`. Den kan starta en server på fjärranordningen och överföra [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) styrningsmeddelanden via standardin- och utmatning.

Stöder nyckelutbyte med `curve25519-sha256`, autentiserad kryptering med `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` och `aes128-gcm@openssh.com`, OpenSSH-konfiguration och verifiering av värdar i `known_hosts`, samt `ssh-agent`, nyckelfiler och lösenordsautentisering.

## Användning och gränssnitt

```rust
//! Demonstrerar hur man analyserar ett fjärrmål, läser OpenSSH-konfigurationsregler, eskalerar fjärrkommandon och initierar en `SshTarget`.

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

### Analys av fjärrmål

`parse_remote_spec` analyserar formaten `user@host:path`, `[ipv6]:path` och `ssh://`. `SshTarget` kombinerar `~/.ssh/config` (inklusive `ProxyJump` och `RequestTTY`) med överskrivningsparametrar från kommandoraden för att skapa det slutgiltiga anslutningsmålet.

### SSH-klient och exekveringskanal

`SshClient` slutför anslutningshandskakningen via `hio`-asynkrona TCP-strömmar och stöder nyckelfiler, `ssh-agent` eller lösenordsautentisering (den fullständiga `Debug`-utmatningen för `SshAuthConfig` avmaskeras helt, och vid sessionens avslutning nollas nyckelmaterialet för AEAD, `Poly1305` och `PadRng`).

`SshExecChannel` öppnar en fjärrkanal för exekvering på en enskild anslutning och tillåter dubbelriktad läsning och skrivning av standardströmmar med bytebaserade fönster. Den stöder iterativa flerstegs-`ProxyJump` (med ett djupgräns på 8) samt aktiv KEX-nyckelomsättning från klienten, utlöst av antingen överförda bytes eller tid. Vid strict-KEX återställs sekvensnumren och väntande uppgifter väcks. Funktionen `test-util` kan aktiveras för att exportera en återanvändbar testmockup, `MockSshServer`.

### Styrningskanal

- `SshControlChannel`: etablerar en `ControlChannel` på en redan autentiserad `SshExecChannel`, läser inramningsprefixet `MPCTL1\n` och skickar och tar emot [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-styrningsmeddelanden med längdprefix. Om den exekverbara filen saknas på fjärranordningen (exitkod 127) returneras ett felmeddelande med instruktioner om installation.
- `StdioControlChannel`: serverimplementering som skickar och tar emot [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-styrningsmeddelanden med 4-byte big-endian-längdprefix via standardin- och utmatningspipelines.

### Policy för värdnycklar

`HostKeyPolicy` styr verifieringsbeteendet för `~/.ssh/known_hosts`: `Strict` kräver exakt matchning, `AcceptNew` litar på nyckeln vid första användningen och skriver in den, och `Insecure` hoppar över verifieringen.
