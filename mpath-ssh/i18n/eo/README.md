# Transdono de la kontrola surfaco

`mpath-ssh` rekte efektivigas la protokolan stakon SSHv2 sur la asinkrona rultempo de `hio`, sen dependi de eksteraj subprocesoj `ssh` aŭ `tokio`. Ĝi povas lanĉi la servilon ĉe la malproksima flanko kaj transdoni kontrolajn signalojn de [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) per la normaj eniga kaj eliga fluoj.

Ĝi subtenas ŝlosilinterŝanĝon per `curve25519-sha256`, aŭtentigitan ĉifradon per `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` kaj `aes128-gcm@openssh.com`, agordojn de OpenSSH kaj kontrolon de gastoj per `known_hosts`, kaj ankaŭ `ssh-agent`, ŝlosilajn dosierojn kaj ŝlosilvortan aŭtentigon.

## Uzo kaj interfaĉoj

```rust
//! Ekzemplo pri analizo de malproksima celo, legado de agordaj reguloj de OpenSSH, eskapigo de malproksimaj komandoj kaj inicialigo de `SshTarget`.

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

### Analizo de malproksimaj celoj

`parse_remote_spec` analizas formojn `user@host:path`, `[ipv6]:path` kaj `ssh://`. `SshTarget` kombinas `~/.ssh/config` (inkluzive de `ProxyJump` kaj `RequestTTY`) kun superregaj parametroj de la komandlinio por generi la finan konektan celon.

### SSH-kliento kaj plenuma kanalo

`SshClient` plenumas la transdona manŝakadon per asinkrona TCP-fluo de `hio` kaj subtenas aŭtentigon per ŝlosila dosiero, `ssh-agent` aŭ ŝlosilvorto (la `Debug`-eligo de `SshAuthConfig` plene maskas ĉiujn sekretojn; ĉe detruo de la sesio ĝi nuligas la ŝlosilmateriaĵojn de AEAD, `Poly1305` kaj `PadRng`).

`SshExecChannel` malfermas malproksiman plenuman kanalon sur unu konekto kaj duflanke legas kaj skribas en la normaj fluoj laŭ bajtaj fenestroj; ĝi subtenas iteracian plurŝtupan `ProxyJump` (kun profunda limo de 8) kaj klient-initiitan ŝlosilrenovigon per KEX, aktivigeblan laŭ transdonitaj bajtoj aŭ daŭro. Sub strict-KEX ĝi resetas la numeradon kaj vekas atendantajn taskojn. Aktivigo de la trajto `test-util` ebligas eksporti reuseblan testan anstataŭaĵon `MockSshServer`.

### Kontrola kanalo

- `SshControlChannel`: starigas `ControlChannel` sur jam aŭtentigita `SshExecChannel`, legas la antaŭan kadron `MPCTL1\n` kaj sendas kaj ricevas kontrolajn mesaĝojn de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) kun longoprefikso; se la malproksima flanko ne havas la plenumigeblan dosieron (elira kodo 127), ĝi returnas eraron kun instala indiko.
- `StdioControlChannel`: servila efektivigo, kiu sendas kaj ricevas kontrolajn mesaĝojn de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) per normaj eniga kaj eliga pipoj, kun 4-bajta grand-endia longoprefikso.

### Politiko pri gastaj ŝlosiloj

`HostKeyPolicy` regas la kontrolon de signaturoj en `~/.ssh/known_hosts`: `Strict` strikte kongruigas, `AcceptNew` unufoje fidas kaj skribas la ŝlosilon, kaj `Insecure` preterlasas la kontrolon.
