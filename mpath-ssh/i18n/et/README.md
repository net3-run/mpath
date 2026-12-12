# Kaugjuhtimispinna edastus

`mpath-ssh` rakendab `hio` asünkroonse töökeskkonna peal otse SSHv2 protokollihoone, ilma et oleks sõltuv välistest `ssh` alamprotsessidest või `tokio`-st. See suudab kaugelt käivitada serveri ja edastada standardse sisendi ja väljundi kaudu [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) juhtsignaale.

Toetab `curve25519-sha256` võtmevahetust, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` ja `aes128-gcm@openssh.com` autentimisekrüpteeringut, OpenSSH-i konfiguratsiooni ning `known_hosts` hostide kontrolli, samuti `ssh-agent`-i, võtmefailide ja parooli autentimist.

## Kasutamine ja liidesed

```rust
//! Näitab, kuidas analüüsida kaugset sihtkohta, lugeda OpenSSH-i konfiguratsioonireegleid, kaugseid käsklusi escape'ida ning alustada `SshTarget`-i.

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

### Kaugse sihtkoha analüüs

`parse_remote_spec` analüüsib vorminguid `user@host:path`, `[ipv6]:path` ja `ssh://`. `SshTarget` ühendab `~/.ssh/config`-i (sealhulgas `ProxyJump` ja `RequestTTY`) ning käsurealt üle kirjutatavad parameetrid, et moodustada lõplik ühendussihtkoht.

### SSH-klient ja täitmiskanal

`SshClient` viib `hio` asünkroonse TCP-voo põhjal läbi edastuse käivitamise ning toetab võtmefailide, `ssh-agent`-i või parooli autentimist (`SshAuthConfig`-i `Debug`-väljund eemaldab täielikult tundlikud andmed; seansi lõpetamisel nullitakse AEAD-i, `Poly1305`-i ja `PadRng`-i võtmematerjalid).

`SshExecChannel` avab ühe ühenduse peal kaugse täitmiskanali ning loeb ja kirjutab standardvoogus kahesuunaliselt baitide akende järgi; toetab iteratiivset mitme hüppega `ProxyJump`-i (sügavuse piir 8) ning klientpoolset aktiivset KEX-i võtmevahetust, mis käivitub edastatud baitide arvu või kestuse järgi. Strict-KEX-i korral lähtestatakse järjekorranumbrid ja äratatakse ootavad ülesanded. `test-util`-i funktsionaalsuse lubamisel saab eksportida taaskasutatava `MockSshServer`-i testasendaja.

### Juhtkanal

- `SshControlChannel`: loob juba autenditud `SshExecChannel`-i peale `ControlChannel`-i, loeb `MPCTL1\n` eelkäivat raami ning saadab ja võtab vastu pikkusega eesmärgistatud [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) juhtsõnumeid; kui kaugsest süsteemist puudub täidetav fail, tagastatakse installimissoovitusega vea.
- `StdioControlChannel`: serveripoolne rakendus, mis saadab ja võtab standardse sisendi ning väljundi torude kaudu vastu 4-baidise suurendi eesmärgistatud [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) juhtsõnumeid.

### Võrguhosti võtmepoliitika

`HostKeyPolicy` juhib `~/.ssh/known_hosts`-i allkirjakontrolli käitumist: `Strict` nõuab rangelt vastavust, `AcceptNew` usaldab esimest korda ja kirjutab salvestisse, `Insecure` jätab kontrollimata.
