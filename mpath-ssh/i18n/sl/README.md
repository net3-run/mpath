# Prenos krmilne ravnine na daljavo

`mpath-ssh` neposredno implementira protokolni sklad SSHv2 na asinhronem izvajalnem okolju `hio`, ne da bi bil odvisen od zunanjega podprocesa `ssh` ali `tokio`. Na oddaljenem sistemu lahko zažene strežnik in prek standardnega vhoda in izhoda prenaša krmilne signale [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl).

Podpira izmenjavo ključev `curve25519-sha256`, avtentificirano šifriranje `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` in `aes128-gcm@openssh.com`, konfiguracijo OpenSSH in preverjanje gostiteljev `known_hosts` ter preverjanje pristnosti z `ssh-agent`, datoteko ključa in geslom.

## Uporaba in vmesniki

```rust
//! Prikazuje razčlenjevanje oddaljenega cilja, branje pravil konfiguracije OpenSSH, ubežanje posebnih znakov v oddaljenem ukazu in inicializacijo `SshTarget`.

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

### Razčlenjevanje oddaljenih ciljev

`parse_remote_spec` razčlenjuje oblike `user@host:path`, `[ipv6]:path` in `ssh://`. `SshTarget` združi `~/.ssh/config` (vključno s `ProxyJump` in `RequestTTY`) ter parametre za preglasitev iz ukazne vrstice in ustvari končni cilj povezave.

### Odjemalec SSH in izvršilni kanal

`SshClient` na podlagi asinhronega toka TCP v `hio` izvede rokovanje prenosa in podpira preverjanje pristnosti z datoteko ključa, `ssh-agent` ali geslom (izpis `Debug` za `SshAuthConfig` je v celoti prikrit; ob uničenju seje se ključni material AEAD, `Poly1305` in `PadRng` izniči).

`SshExecChannel` na eni sami povezavi odpre kanal za oddaljeno izvrševanje in dvosmerno bere ter piše standardne tokove po bajtnih oknih; podpira ponavljajoče se večkratne preskoke `ProxyJump` (največja globina 8) ter na pobudo odjemalca sproženo menjavo ključev KEX glede na prenesene bajte ali čas, pri strict-KEX pa se zaporedne številke ponastavijo in prebudijo čakajoče naloge. Z omogočeno funkcijo `test-util` je mogoče izvoziti večkrat uporabno testno zamenjavo `MockSshServer`.

### Krmilni kanal

- `SshControlChannel`: na že preverjenem `SshExecChannel` vzpostavi `ControlChannel`, prebere uvodni okvir `MPCTL1\n` ter pošilja in sprejema krmilna sporočila [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) z dolžinsko predpono; kadar na oddaljenem sistemu manjka izvršljiva datoteka (koda izhoda 127), vrne napako z namigom za namestitev.
- `StdioControlChannel`: implementacija na strani strežnika, ki prek cevi standardnega vhoda in izhoda pošilja in sprejema krmilna sporočila [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) s 4-bajtno dolžinsko predpono v velikem endianu.

### Pravilnik gostiteljskih ključev

`HostKeyPolicy` nadzoruje vedenje preverjanja podpisov v `~/.ssh/known_hosts`: `Strict` zahteva strogo ujemanje, `AcceptNew` ob prvi uporabi ključ zaupa in ga zapiše, `Insecure` pa preverjanje preskoči.
