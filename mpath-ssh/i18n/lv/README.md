# Attālās vadības plaknes pārraide

`mpath-ssh` tieši uz `hio` asinhronās izpildvides īsteno SSHv2 protokola kaudzi, neizmantojot ārēju `ssh` apakšprocesu vai `tokio`. Tas var palaidīt serveri attālinātā sistēmā un ar standarta ievades un izvades starpniecību pārraidīt [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) vadības signālus.

Atbalstīta ir `curve25519-sha256` atslēgu apmaiņa, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` un `aes128-gcm@openssh.com` autentificētā šifrēšana, OpenSSH konfigurācija un `known_hosts` resursdatora pārbaude, kā arī `ssh-agent`, atslēgu failu un paroles autentifikācija.

## Izmantošana un saskarnes

```rust
//! Demonstrē attālinātā mērķa parsēšanu, OpenSSH konfigurācijas noteikumu lasīšanu, attālinātās komandas aizbēgšanu un `SshTarget` inicializēšanu.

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

### Attālinātā mērķa parsēšana

`parse_remote_spec` parsē `user@host:path`, `[ipv6]:path` un `ssh://` formas. `SshTarget`, apvienojot `~/.ssh/config` (ieskaitot `ProxyJump` un `RequestTTY`) un komandrindas pārklājošos parametrus, izveido galīgo savienojuma mērķi.

### SSH klients un izpildes kanāls

`SshClient`, izmantojot `hio` asinhrono TCP plūsmu, pabeidz pārraides saskaņošanu un atbalsta atslēgu faila, `ssh-agent` vai paroles autentifikāciju (`SshAuthConfig` `Debug` izvade tiek pilnībā aizsegta; sesijas iznīcināšanas laikā tiek notīrīti AEAD, `Poly1305` un `PadRng` atslēgu materiāli).

`SshExecChannel` vienā savienojumā atver attālināto izpildes kanālu un abos virzienos lasa un raksta standarta plūsmas pēc baitu loga; tas atbalsta iteratīvu vairāku lēcienu `ProxyJump` (dziļuma ierobežojums 8) un klienta aktīvu KEX atslēgu nomaiņu, ko ierosina pārraidīto baitu skaits vai ilgums; strict-KEX režīmā secības numurs tiek atiestatīts un gaidošie uzdevumi tiek modināti. Iespējojot `test-util` līdzekli, var eksportēt atkārtoti izmantojamu `MockSshServer` testa aizstājēju.

### Vadības kanāls

- `SshControlChannel`: autentificētā `SshExecChannel` ietvaros izveido `ControlChannel`, nolasa `MPCTL1\n` sākuma kadru un pārraida un saņem ar garuma prefiksu kodētus [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) vadības ziņojumus; ja attālinātajā sistēmā trūkst izpildāmā faila (iziešanas kods 127), tiek atgriezta kļūda ar instalēšanas norādi.
- `StdioControlChannel`: servera puses implementācija, kas, izmantojot standarta ievades un izvades caurules, pārraida un saņem ar 4 baitu lielendaina garuma prefiksu kodētus [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) vadības ziņojumus.

### Resursdatora atslēgu politika

`HostKeyPolicy` kontrolē `~/.ssh/known_hosts` paraksta pārbaudes darbību: `Strict` nodrošina stingru atbilstību, `AcceptNew` pirmajā reizē piešķir uzticamību un ieraksta to, bet `Insecure` izlaiž pārbaudi.
