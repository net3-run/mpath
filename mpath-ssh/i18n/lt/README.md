# Nuotolinio valdymo kanalo perdavimas

`mpath-ssh` tiesiogiai realizuoja SSHv2 protokolo krūvą `hio` asinchroninėje vykdymo aplinkoje, nepasikliaudamas išoriniais `ssh` subprocesais ar `tokio`. Jis gali nuotoliniu būdu paleisti serverį ir per standartinę įvestį bei išvestį perduoti [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) valdymo signalus.

Palaikomas `curve25519-sha256` raktų susitarimas, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` ir `aes128-gcm@openssh.com` autentifikuotas šifravimas, OpenSSH konfigūracija bei `known_hosts` prieglobsių patikra, taip pat `ssh-agent`, raktų failų ir slaptažodžių autentifikavimas.

## Naudojimas ir sąsajos

```rust
//! Pavyzdys, kaip analizuojamas nuotolinis tikslas, skaitomos OpenSSH konfigūracijos taisyklės, ekranuojami nuotoliniai komandai ir inicijuojamas `SshTarget`.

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

### Nuotolinių tikslų analizė

`parse_remote_spec` analizuoja `user@host:path`, `[ipv6]:path` ir `ssh://` formato adresus. `SshTarget`, atsižvelgdamas į `~/.ssh/config` (įskaitant `ProxyJump` ir `RequestTTY`) bei komandinės eilutės persidengiančius parametrus, sukuria galutinį jungties tikslą.

### SSH klientas ir vykdymo kanalas

`SshClient` remdamasis `hio` asinchronine TCP srove atlieka perdavimo derinimą ir palaiko raktų failų, `ssh-agent` arba slaptažodžių autentifikavimą (`SshAuthConfig` `Debug` išvestis visiškai slėpia jautrius duomenis, o sunaikinus sesiją – nulinami AEAD, `Poly1305` ir `PadRng` raktų duomenys).

`SshExecChannel` vienoje jungtyje atidaro nuotolinio vykdymo kanalą ir dvikryptai skaito bei rašo standartines sroves pagal baitų langą; palaiko iteracinius kelių šuolių `ProxyJump` (gylis neviršija 8) ir kliento inicijuotą KEX raktų keitimą, kurį sukelia perduoti baitai arba laikas. Taikant strict-KEX, seka nulinama ir pažadinami laukiantys uždaviniai. Įjungus `test-util` funkcionalumą galima eksportuoti pakartotinai naudojamą `MockSshServer` testinį pakaitalą.

### Valdymo kanalas

- `SshControlChannel`: autentifikuotame `SshExecChannel` sukuria `ControlChannel`, skaito `MPCTL1\n` pradinį kadrą ir siunčia bei priima ilgio prefiksuotas [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) valdymo žinutes; kai nuotoliniame įrenginyje trūksta vykdomojo failo (išėjimo kodas 127), grąžinama klaida su įdiegimo pasiūlymu.
- `StdioControlChannel`: serverio implementacija, kuri per standartinės įvesties ir išvesties kanalus siunčia bei priima 4 baitų didžiojo pabaigos formato ilgio prefiksuotas [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) valdymo žinutes.

### Prieglobsčio raktų politika

`HostKeyPolicy` valdo `~/.ssh/known_hosts` parašų patikros elgesį: `Strict` – griežtai atitinka, `AcceptNew` – pirmą kartą patikimas ir įrašomas, `Insecure` – patikra praleidžiama.
