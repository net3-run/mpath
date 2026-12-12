# Overførsel via fjernstyringsflade

`mpath-ssh` implementerer SSHv2-protokolstakken direkte på `hio`-asynkrone kørestrømme uden at være afhængig af eksterne `ssh`-subprocesser eller `tokio`. Den kan starte serveren på fjernsystemet og overføre kontrolsignaler fra [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) via standardind- og -udgang.

Understøtter nøgleudveksling med `curve25519-sha256`, autentificeret kryptering med `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` og `aes128-gcm@openssh.com`, OpenSSH-konfiguration og kontrol af værter i `known_hosts` samt `ssh-agent`, nøglefiler og adgangskodeautentificering.

## Brug og grænseflader

```rust
//! Eksempel på analyse af et fjernmål, læsning af OpenSSH-konfigurationsregler, escapning af fjernkommandoer og initialisering af `SshTarget`.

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

### Analyse af fjernmål

`parse_remote_spec` analyserer formaterne `user@host:path`, `[ipv6]:path` og `ssh://`. `SshTarget` kombinerer `~/.ssh/config` (herunder `ProxyJump` og `RequestTTY`) med parametre, der overskrives fra kommandolinjen, for at generere det endelige forbindelsesmål.

### SSH-klient og udførelseskanal

`SshClient` gennemfører overførselshåndtrykket baseret på `hio`-asynkrone TCP-strømme og understøtter nøglefiler, `ssh-agent` eller adgangskodeautentificering. `Debug`-udskrivningen fra `SshAuthConfig` anonymiseres fuldstændigt, og ved sletning af sessionen nulstilles nøglemateriale for AEAD, `Poly1305` og `PadRng`.

`SshExecChannel` åbner en fjern udførelseskanal på en enkelt forbindelse og læser og skriver tovejs i standardstrømmene efter et bytevindue. Den understøtter itererede multi-hop-forbindelser med `ProxyJump` (maksimal dybde 8) samt klientinitieret KEX-nøgleudskiftning udløst af overførte bytes eller tid. Ved strict-KEX nulstilles sekvensnumrene, og ventende opgaver vækkes. Aktivering af funktionen `test-util` eksporterer en genbrugelig testersstatning i form af `MockSshServer`.

### Kontrolkanal

- `SshControlChannel`: Opretter en `ControlChannel` på en allerede autentificeret `SshExecChannel`, læser indledende rammer med `MPCTL1\n` og sender og modtager [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-kontrolmeddelelser med længdepræfikser. Hvis den eksekverbare fil mangler på fjernsystemet (afslutningskode 127), returneres en fejl med en anvisning om installation.
- `StdioControlChannel`: Serverimplementering, der sender og modtager [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-kontrolmeddelelser med 4-byte big-endian-længdepræfikser via rør baseret på standardind- og -udgang.

### Politik for værtssignaturnøgler

`HostKeyPolicy` styrer signaturkontrol af `~/.ssh/known_hosts`: `Strict` kræver en nøjagtig matchning, `AcceptNew` tillader første gangs fortrolighed og skriver oplysningerne ind, mens `Insecure` springer kontrollen over.
