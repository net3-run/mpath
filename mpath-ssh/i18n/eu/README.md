# Urrutiko kontrol-azaleko transmisioa

`mpath-ssh`-k SSHv2 protokolo-piloa zuzenean inplementatzen du `hio`-ren exekuzio asinkronoan, kanpoko `ssh` azpiprozesurik edo `tokio`-rik gabe. Urrutiko aldean zerbitzaria abiaraz dezake, eta sarrera-irteera estandarraren bidez [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) kontrol-seinaleak transmititu.

`curve25519-sha256` giltza-trukea, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` eta `aes128-gcm@openssh.com` enkriptatze autentikatua, OpenSSH konfigurazioa eta `known_hosts` ostalarien egiaztapena, baita `ssh-agent`, giltza-fitxategiak eta pasahitz bidezko autentifikazioa ere onartzen ditu.

## Erabilera eta interfazeak

```rust
//! Urrutiko helburua analisatzeko, OpenSSH konfigurazio-arauak irakurtzeko, urrutiko komandoak eskaipatzeko eta `SshTarget` hasieratzeko adibidea.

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

### Urrutiko helburuen analisia

`parse_remote_spec`-ek `user@host:path`, `[ipv6]:path` eta `ssh://` formatuak analizatzen ditu. `SshTarget`-ek `~/.ssh/config` fitxategia (`ProxyJump` eta `RequestTTY` barne) eta komando-lerroko gainidazte-parametroak konbinatzen ditu azken konexio-helburua sortzeko.

### SSH bezeroa eta exekuzio-kanala

`SshClient`-ek `hio`-ren TCP fluxu asinkronoan oinarrituta osatzen du transmisio-esku-kolpeak, eta giltza-fitxategiak, `ssh-agent` edo pasahitz bidezko autentifikazioa onartzen du (`SshAuthConfig`-ren `Debug` irteerak guztiz maskaratzen du; saioa suntsitzean, AEAD, `Poly1305` eta `PadRng` giltza-materialak zeroetara garbitzen dira).

`SshExecChannel`-ek urrutiko exekuzio-kanal bat irekitzen du konexio bakarrean, eta bi noranzkoetan irakurtzen eta idazten ditu fluxu estandarrak byte-leiho baten arabera. `ProxyJump` bidezko jauzi anitz iteratiboak (8ko sakoneraren muga) eta transmisio-byteen edo iraupenaren arabera bezeroak bultzatutako KEX giltza-errotazioa onartzen ditu; strict-KEX moduan, zenbaketa berrabiarazten da eta zain dauden zereginak aktibatzen dira. `test-util` ezaugarria aktibatuz, berrerabilgarriak diren `MockSshServer` proba-ordezkariak esportatu daitezke.

### Kontrol-kanala

- `SshControlChannel`: `SshExecChannel` autentifikatu batean `ControlChannel` bat sortzen du; `MPCTL1\n` aitzindari-markoa irakurtzen du, eta luzera-prefikioa duten [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) kontrol-mezuak bidaltzen eta jasotzen ditu. Urrutiko aldean exekuzgaiaren bat falta bada (127 irteera-kodea), instalazio-promptaren errorea itzultzen du.
- `StdioControlChannel`: zerbitzariaren inplementazioa; sarrera-irteera estandarretako pibotetan oinarrituta, 4 byteko big-endian luzera-prefikioa duten [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) kontrol-mezuak bidaltzen eta jasotzen ditu.

### Ostialariaren giltzen politika

`HostKeyPolicy`-k `~/.ssh/known_hosts` fitxategiko sinadura-egiaztapenaren portaera kontrolatzen du: `Strict`-ek zorrotz egiaztatzen du; `AcceptNew`-ek lehen aldiz fidatzen da eta sarrera idazten du; `Insecure`-k egiaztapena saltatzen du.
