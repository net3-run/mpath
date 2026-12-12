# Etäohjaustason siirto

`mpath-ssh` toteuttaa SSHv2-protokollapinon suoraan `hio`-asynkronisessa suoritusympäristössä ilman ulkoisia `ssh`-aliprosesseja tai `tokio`-riippuvuutta. Se voi käynnistää palvelimen etäpäässä ja välittää [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) -ohjaussignaalit standarditulon ja -lähdön kautta.

Tukee `curve25519-sha256`-avaintenvaihtoa, `chacha20-poly1305@openssh.com`-, `aes256-gcm@openssh.com`- ja `aes128-gcm@openssh.com`-todennettua salausta, OpenSSH-kokoonpanoa ja `known_hosts`-isäntävarmennusta sekä `ssh-agent`-, avaintiedosto- ja salasanatodennusta.

## Käyttö ja rajapinnat

```rust
//! Havainnollistaa etäkohteen jäsentämisen, OpenSSH-kokoonpanosääntöjen lukemisen, etäkomentojen escapetuksen ja `SshTarget`-olion alustuksen.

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

### Etäkohteen jäsentäminen

`parse_remote_spec` jäsentää muodot `user@host:path`, `[ipv6]:path` ja `ssh://`. `SshTarget` yhdistää `~/.ssh/config`-tiedoston (sisältäen `ProxyJump` ja `RequestTTY`) sekä komentorivin ohitusparametrit ja muodostaa lopullisen yhteyskohteen.

### SSH-asiakas ja suorituskanava

`SshClient` suorittaa siirtohandshaken `hio`-asynkronisen TCP-virran pohjalta ja tukee avaintiedosto-, `ssh-agent`- tai salasanatodennusta (`SshAuthConfig`-olion `Debug`-tuloste on täysin redaktoitu, ja istunnon tuhoutuessa AEAD-, `Poly1305`- ja `PadRng`-avainmateriaalit nollataan).

`SshExecChannel` avaa etäsuorituskanavan yhdelle yhteydelle ja lukee sekä kirjoittaa standardivirtoja kaksisuuntaisesti tavuikkunan mukaisesti; se tukee iteratiivisia usean hypyn `ProxyJump`-siirtymiä (syvyysraja 8) sekä siirrettyjen tavujen tai keston perusteella käynnistyviä asiakkaan aloittamia KEX-avaintenvaihtoja, ja strict-KEX-tilassa sekvenssinumerot nollataan ja odottavat tehtävät herätetään. `test-util`-ominaisuuden käyttöönotto mahdollistaa uudelleenkäytettävän `MockSshServer`-testisijaisen viennin.

### Ohjauskanava

- `SshControlChannel`: muodostaa `ControlChannel`-kanavan todennetun `SshExecChannel`-kanavan päälle, lukee `MPCTL1\n`-johdantokehyksen ja lähettää sekä vastaanottaa pituusetuliitteisiä [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) -ohjausviestejä; kun etäpäässä ei ole suoritettavaa tiedostoa (poistumiskoodi 127), palautetaan asennusohjevirhe.
- `StdioControlChannel`: palvelinpuolen toteutus, joka lähettää ja vastaanottaa 4 tavun big-endian-pituusetuliitteisiä [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) -ohjausviestejä standarditulo- ja -lähtöputkien kautta.

### Isäntäavainkäytäntö

`HostKeyPolicy` ohjaa `~/.ssh/known_hosts`-tiedoston allekirjoituksen varmennuskäyttäytymistä: `Strict` vaatii tarkan vastaavuuden, `AcceptNew` luottaa ensimmäisellä kerralla ja kirjoittaa tiedon, `Insecure` ohittaa varmennuksen.
