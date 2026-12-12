# Fjernkontrollflate-overføring

`mpath-ssh` implementerer SSHv2-protokollstakken direkte på den asynkrone køyremiljøet `hio`, utan å vere avhengig av eksterne `ssh`-delprosessar eller `tokio`. Det kan starte ein tenar på fjernmaskina og overføre [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl)-styringssignal via standardinn- og -utdata.

Støttar nøkkelutveksling med `curve25519-sha256`, autentisert kryptering med `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` og `aes128-gcm@openssh.com`, OpenSSH-konfigurasjon og vertskontroll i `known_hosts`, i tillegg til `ssh-agent`, nøkkelfiler og passordautentisering.

## Bruk og grensesnitt

```rust
//! Demonstrerer korleis ein analyserer eit fjernmål, les OpenSSH-konfigurasjonsreglar, eskaperer fjernkommandoar og initierar `SshTarget`.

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

`parse_remote_spec` analyserer `user@host:path`, `[ipv6]:path` og `ssh://`-format. `SshTarget` kombinerer `~/.ssh/config` (inkludert `ProxyJump` og `RequestTTY`) med kommandolinjeparametrar som overskriv konfigurasjonen, og genererer det endelege tilkoplingsmålet.

### SSH-klient og utføringskanal

`SshClient` gjennomfører overføringshandskakinga via asynkrone TCP-strøymar frå `hio` og støttar nøkkelfil, `ssh-agent` eller passordautentisering (heile `Debug`-utdata frå `SshAuthConfig` blir avsensitivisert, og AEAD-, `Poly1305`- og `PadRng`-nøkkelmateriale blir nullstilt når økta blir sletta).

`SshExecChannel` opnar ein fjern utføringskanal over éin tilkopling og les og skriv tovegs i standardstraumane med bytevinduar; støttar itererte fleirhopp `ProxyJump` (med ein djupnegrænse på 8) og aktiv KEX-nøkkelrutering frå klienten, utløyst av anten overførte byte eller tid, med sekvensnummernullstilling og vekking av venta oppgåver ved strict-KEX. Aktivering av `test-util`-funksjonaliteten gjer det mogleg å eksportere ein gjenbrukbar `MockSshServer`-teststubb.

### Styringskanal

- `SshControlChannel`: Opprettar ein `ControlChannel` på ein allereie autentisert `SshExecChannel`, les innleiande ramme med `MPCTL1\n` og sender og tek imot [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-styringsmeldingar med lengdeprefiks; ved mangel på køyrbar fil på fjernmaskina (avsluttingskode 127) returnerer han ein feilmelding med installasjonsinstruksjonar.
- `StdioControlChannel`: Tenarimplementasjon som sender og tek imot [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-styringsmeldingar med 4-byte stor-endian-lengdeprefiks via standardinn- og -utdata.

### Vertsnøkkelstrategi

`HostKeyPolicy` styrer signaturkontrollen i `~/.ssh/known_hosts`: `Strict` krev nøyaktig samsvar, `AcceptNew` godtek og skriv ved første gong, medan `Insecure` hoppar over kontrollen.
