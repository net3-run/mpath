# Afstandbeheervlak-oordrag

`mpath-ssh` implementeer die SSHv2-protokolstapel direk op die `hio`-asinhroniese looptyd, sonder om op eksterne `ssh`-subprosesse of `tokio` staat te maak. Dit kan die bediener aan die afstandkant begin en [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl)-beheerseine deur standaardinvoer en -uitvoer oordra.

Ondersteuning vir `curve25519-sha256`-sleuteluitruiling, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` en `aes128-gcm@openssh.com`-geverifieerde enkripsie, OpenSSH-konfigurasie en `known_hosts`-hostverifikasie, sowel as `ssh-agent`-, sleutellêer- en wagwoordverifikasie.

## Gebruik en koppelvlakke

```rust
//! Demonstreer die ontleding van 'n afstandteiken, lees van OpenSSH-konfigurasierreëls, ontsnap van afstandopdragte en inisialiseer `SshTarget`.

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

### Ontleding van afstandteikens

`parse_remote_spec` ontleed `user@host:path`, `[ipv6]:path` en `ssh://`-vorms. `SshTarget` kombineer `~/.ssh/config` (insluitend `ProxyJump` en `RequestTTY`) met opdragreël-oorheersingsparameters om die finale verbindingsteiken te genereer.

### SSH-kliënt en uitvoerkanaal

`SshClient` voltooi die oordraghanddruk op grond van `hio`-asinhroniese TCP-strome en ondersteun sleutellêer-, `ssh-agent`- of wagwoordverifikasie (die `Debug`-uitvoer van `SshAuthConfig` word volledig ontken; wanneer die sessie vernietig word, word AEAD-, `Poly1305`- en `PadRng`-sleutelmateriaal uitgevee).

`SshExecChannel` open 'n afstanduitvoerkanaal op 'n enkele verbinding en lees en skryf tweerigting standaardstrome volgens 'n greepvenster; dit ondersteun iteratiewe meervoudige spronge met `ProxyJump` (dieptelimiet 8) en kliëntgeïnisieerde KEX-sleutelrotasie wat deur oorgedraagde grepe of tydsduur geaktiveer word; onder strict-KEX word volgnommers herstel en wagende take gewek. Deur die `test-util`-kenmerk te aktiveer, kan 'n herbruikbare `MockSshServer`-toetsvervanger uitgevoer word.

### Beheerkanaal

- `SshControlChannel`: stel 'n `ControlChannel` op op 'n reeds geauthentiseerde `SshExecChannel`, lees die `MPCTL1\n`-voorloopraam, stuur en ontvang [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-beheerboodskappe met lengtevoorvoegsel; wanneer die uitvoerbare lêer aan die afstandkant ontbreek (uitkode 127), word 'n fout met 'n installasiewenk teruggegee.
- `StdioControlChannel`: bedienerimplementering, stuur en ontvang [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-beheerboodskappe met 'n 4-grepe groot-endiaan lengtevoorvoegsel deur standaardinvoer- en -uitvoerpype.

### Hostsleutelbeleid

`HostKeyPolicy` beheer die handtekeningverifikasiereaksie van `~/.ssh/known_hosts`: `Strict` pas streng ooreen, `AcceptNew` vertrou die eerste keer en skryf dit, `Insecure` slaan verifikasie oor.
