# Přenos vzdálené ovládací roviny

`mpath-ssh` přímo implementuje protokolové vrstvy SSHv2 na asynchronním běhovém prostředí `hio` a nezávisí na externím podprocesu `ssh` ani na `tokio`. Dokáže na vzdáleném konci spustit server a prostřednictvím standardního vstupu a výstupu předávat řídicí signály [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl).

Podporuje výměnu klíčů `curve25519-sha256`, autenticke šifrování `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` a `aes128-gcm@openssh.com`, konfiguraci OpenSSH a ověřování hostitelů v `known_hosts`, a také `ssh-agent`, soubory klíčů a ověřování heslem.

## Použití a rozhraní

```rust
//! Ukázka analýzy vzdáleného cíle, načtení pravidel konfigurace OpenSSH, escapeování vzdálených příkazů a inicializace `SshTarget`.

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

### Analýza vzdálených cílů

`parse_remote_spec` analyzuje formáty `user@host:path`, `[ipv6]:path` a `ssh://`. `SshTarget` kombinuje `~/.ssh/config` (včetně `ProxyJump` a `RequestTTY`) s přepsanými parametry z příkazového řádku a vytváří konečný cíl připojení.

### Klient SSH a kanál pro provádění

`SshClient` pomocí asynchronního toku TCP v `hio` dokončuje přenosové navázání spojení a podporuje ověřování pomocí souboru klíče, `ssh-agent` nebo hesla (výstup `Debug` pro `SshAuthConfig` je plně anonymizován; při zničení relace se vymažou klíčové materiály AEAD, `Poly1305` a `PadRng`).

`SshExecChannel` otevírá na jednom spojení vzdálený kanál pro provádění a dvousměrně čte a zapisuje standardní toky podle okna v bajtech; podporuje iterativní víceúrovňové přeskoky `ProxyJump` (s hloubkovým limitem 8) i aktivní výměnu klíčů KEX na straně klienta spuštěnou počtem přenesených bajtů nebo dobou trvání. Při strict-KEX se resetuje pořadové číslo a probudí čekající úlohy. Aktivací funkcionality `test-util` lze exportovat znovu použitelnou testovací náhražku `MockSshServer`.

### Řídicí kanál

- `SshControlChannel`: na ověřeném `SshExecChannel` vytváří `ControlChannel`, čte rámec začínající `MPCTL1\n` a přenáší řídicí zprávy [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) s předponou délky; pokud na vzdáleném konci chybí spustitelný soubor (kód ukončení 127), vrátí chybovou zprávu s výzvou k instalaci.
- `StdioControlChannel`: implementace na straně serveru, která pomocí potrubí standardního vstupu a výstupu přenáší řídicí zprávy [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) s 4bajtovou big-endianovou předponou délky.

### Strategie pro klíče hostitelů

`HostKeyPolicy` řídí ověřování podpisů v `~/.ssh/known_hosts`: `Strict` vyžaduje přesnou shodu, `AcceptNew` při prvním použití důvěří a zápis provede, `Insecure` ověřování přeskočí.
