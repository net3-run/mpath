# Távoli vezérlősík átvitele

`mpath-ssh` közvetlenül a `hio` aszinkron futtatókörnyezetén valósítja meg az SSHv2 protokollvermet, külső `ssh` alprocessz vagy `tokio` nélkül. Távoli oldalon elindíthatja a szervert, és a standard bemeneten és kimeneten keresztül továbbítja a [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) vezérlőjelzéseit.

Támogatja a `curve25519-sha256` kulcscserét, a `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` és `aes128-gcm@openssh.com` hitelesített titkosítást, az OpenSSH konfigurációt és a `known_hosts` gazdagép-ellenőrzést, valamint az `ssh-agent`, kulcsfájl és jelszavas hitelesítést.

## Használat és interfészek

```rust
//! Példa a távoli cél elemzésére, az OpenSSH konfigurációs szabályainak olvasására, a távoli parancsok escape-elésére és az `SshTarget` inicializálására.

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

### Távoli célok elemzése

`parse_remote_spec` elemzi a `user@host:path`, `[ipv6]:path` és `ssh://` formákat. Az `SshTarget` a `~/.ssh/config` fájllal (beleértve a `ProxyJump` és `RequestTTY` beállításokat) és a parancssori felülíró paraméterekkel együtt állítja elő a végső kapcsolódási célt.

### SSH-kliens és végrehajtási csatorna

Az `SshClient` a `hio` aszinkron TCP-folyamán keresztül végzi el az átviteli kézfogást, támogatja a kulcsfájlos, `ssh-agent`-es vagy jelszavas hitelesítést (az `SshAuthConfig` `Debug`-kimenete teljes mértékben maszkolt, a munkamenet megsemmisítésekor az AEAD, `Poly1305` és `PadRng` kulcsanyag nullázódik).

Az `SshExecChannel` egyetlen kapcsolaton nyit távoli végrehajtási csatornát, bájtos ablakok szerint kétirányúan olvassa és írja a standard folyamokat; támogatja az iteratív, többlépcsős `ProxyJump`-ot (legfeljebb 8 szint mélységgel), valamint az átvitt bájtok vagy időtartam alapján kiváltott, kliens által kezdeményezett KEX-kulcsrotációt; strict-KEX esetén a sorszámok visszaállnak és a várakozó feladatok felébrednek. A `test-util` funkció engedélyezésével újrahasznosítható `MockSshServer` teszthelyettesíthető exportálható.

### Vezérlőcsatorna

- `SshControlChannel`: a már hitelesített `SshExecChannel` fölött `ControlChannel`-t hoz létre, beolvassa a `MPCTL1\n` fejléc-keretet, hosszúság-előtaggal ellátott [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) vezérlőüzeneteket küld és fogad; ha a távoli oldalon hiányzik a végrehajtható fájl (127-es kilépési kód), telepítési útmutatást tartalmazó hibát ad vissza.
- `StdioControlChannel`: szerveroldali megvalósítás, amely a standard bemeneti és kimeneti csöveken keresztül 4 bájtos, big-endian hosszúság-előtaggal ellátott [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) vezérlőüzeneteket küld és fogad.

### Gazdagépkulcs-szabályzat

A `HostKeyPolicy` szabályozza a `~/.ssh/known_hosts` aláírás-ellenőrzési viselkedését: a `Strict` szigorú egyezést ír elő, az `AcceptNew` első alkalommal megbízik és beírja a kulcsot, az `Insecure` pedig kihagyja az ellenőrzést.
