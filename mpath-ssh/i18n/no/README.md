# Overføring av fjernkontrollflaten

`mpath-ssh` implementerer SSHv2-protokollstakken direkte på `hio`-asynkrone kjører og er ikke avhengig av eksterne `ssh`-delprosesser eller `tokio`. Den kan starte en server på fjernmaskinen og overføre [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl)-styringssignaler via standardinn- og -utdata.

Støtter nøkkelutveksling med `curve25519-sha256`, autentisert kryptering med `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` og `aes128-gcm@openssh.com`, OpenSSH-konfigurasjon og vertsgodkjenning i `known_hosts`, samt `ssh-agent`, nøkkelfiler og passordautentisering.

## Bruk og grensesnitt

```rust
//! Eksempel på hvordan man analyserer et fjernmål, leser OpenSSH-konfigurasjonsregler, eskaperer fjernkommandoer og initialiserer `SshTarget`.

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

### Analyse av fjernmål

`parse_remote_spec` analyserer formater som `user@host:path`, `[ipv6]:path` og `ssh://`. `SshTarget` kombinerer `~/.ssh/config` (inkludert `ProxyJump` og `RequestTTY`) med kommandolinjeparametre som overskriver innstillingene, og genererer deretter det endelige forbindelsesmålet.

### SSH-klient og kjøringskanal

`SshClient` utfører overføringshåndtrykket ved hjelp av `hio`-asynkrone TCP-strømmer og støtter nøkkelfiler, `ssh-agent` eller passordautentisering (`SshAuthConfig` sin `Debug`-utdata er fullstendig maskert, og AEAD-, `Poly1305`- og `PadRng`-nøkkelmateriale nullstilles ved øktstenging).

`SshExecChannel` åpner en fjernkjøringskanal over én enkelt forbindelse og leser og skriver standardstrømmene i begge retninger med bytevinduer. Den støtter iterativt flerstegs `ProxyJump` (med en dybdegrense på 8) og aktiv KEX-nøkkelbytte fra klienten utløst av antall overførte byte eller tid. Ved strict-KEX tilbakestilles sekvensnummeret og ventende oppgaver vekkes. Aktivering av `test-util`-funksjonaliteten gjør det mulig å eksportere en gjenbrukbar teststatte, `MockSshServer`.

### Styringskanal

- `SshControlChannel`: Oppretter en `ControlChannel` på en allerede autentisert `SshExecChannel`, leser `MPCTL1\n`-innledende ramme og sender/mottar [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-styringsmeldinger med lengdeprefiks. Hvis den eksekverbare filen mangler på fjernmaskinen (avslutningskode 127), returneres en feilmelding med installasjonsinstruksjoner.
- `StdioControlChannel`: Serverimplementasjon som sender og mottar [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-styringsmeldinger med 4-bytes big-endian-lengdeprefiks via standardinn- og -utdatarør.

### Policy for vertsnøkler

`HostKeyPolicy` styrer signaturverifiseringen av `~/.ssh/known_hosts`: `Strict` krever nøyaktig samsvar, `AcceptNew` godtar første gangs tillit og skriver innføringen, mens `Insecure` hopper over verifiseringen.
