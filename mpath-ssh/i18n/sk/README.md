# Prenos cez vzdialenú riadiacu plochu

`mpath-ssh` implementuje protokolový stack SSHv2 priamo na asynchrónnom prostredí `hio`, bez závislosti od externého podprocesu `ssh` alebo `tokio`. Dokáže na vzdialenom zariadení spustiť server a prostredníctvom štandardných vstupov a výstupov prenášať riadiace signály [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl).

Podporuje výmenu kľúčov `curve25519-sha256`, overené šifrovanie `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` a `aes128-gcm@openssh.com`, konfiguráciu OpenSSH a overovanie hostiteľov `known_hosts`, ako aj `ssh-agent`, súbory kľúčov a overovanie heslom.

## Použitie a rozhrania

```rust
//! Ukážka analýzy vzdialeného cieľa, načítania pravidiel konfigurácie OpenSSH, eskapovania vzdialených príkazov a inicializácie `SshTarget`.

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

### Analýza vzdialených cieľov

`parse_remote_spec` analyzuje formáty `user@host:path`, `[ipv6]:path` a `ssh://`. `SshTarget` kombinuje `~/.ssh/config` (vrátane `ProxyJump` a `RequestTTY`) s prepisujúcimi parametrami príkazového riadka a vytvorí konečný cieľ pripojenia.

### Klient SSH a kanál na vykonávanie

`SshClient` pomocou asynchrónneho toku TCP v `hio` dokončí dohodnutie prenosu a podporuje súbory kľúčov, `ssh-agent` alebo overovanie heslom (výstup `Debug` pre `SshAuthConfig` je plne anonymizovaný; pri zničení relácie sa vynulujú kľúčové materiály AEAD, `Poly1305` a `PadRng`).

`SshExecChannel` otvorí na jednom pripojení vzdialený kanál na vykonávanie a obojsmerne číta a zapisuje štandardné toky podľa okienka bajtov; podporuje viacnásobné prepojenia `ProxyJump` (s hĺbkovým limitom 8) aj aktívnu výmenu kľúčov KEX na strane klienta spúšťanú počtom prenesených bajtov alebo časom. Pri striktnom KEX sa obnoví poradové číslo a prebudia sa čakajúce úlohy. Povolením funkcionality `test-util` možno exportovať opakovane použiteľný testovací náhradný objekt `MockSshServer`.

### Riadiaci kanál

- `SshControlChannel`: na overenom `SshExecChannel` vytvorí `ControlChannel`, číta rámce začínajúce sa `MPCTL1\n` a odosiela aj prijíma riadiace správy [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) s dĺžkovou predponou; ak na vzdialenom zariadení chýba spustiteľný súbor (kód ukončenia 127), vráti chybu s výzvou na inštaláciu.
- `StdioControlChannel`: implementácia na strane servera, ktorá prostredníctvom potrubí štandardných vstupov a výstupov odosiela a prijíma riadiace správy [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) so 4-bajtovou veľkoordernou dĺžkovou predponou.

### Stratégie hostiteľských kľúčov

`HostKeyPolicy` riadi overovanie podpisov v `~/.ssh/known_hosts`: `Strict` vyžaduje presnú zhodu, `AcceptNew` pri prvom použití kľúč dôverí a zapíše ho, `Insecure` overovanie preskočí.
