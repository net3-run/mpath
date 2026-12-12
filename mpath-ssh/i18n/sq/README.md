# Transmetimi i faqes së kontrollit nga larg

`mpath-ssh` implementon drejtpërdrejt grumbullin e protokollit SSHv2 mbi motorin asinkron `hio`, pa u mbështetur te nënproceset e jashtme `ssh` apo `tokio`. Mund të ngritë shërbimin në distancë dhe të transmetojë sinjalet e kontrollit të [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) përmes hyrjes dhe daljes standarde.

Mbështet shkëmbimin e çelësave `curve25519-sha256`, kriptimin autentikues `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` dhe `aes128-gcm@openssh.com`, konfigurimin e OpenSSH-së dhe verifikimin e hosteve në `known_hosts`, si edhe `ssh-agent`, skedarët e çelësave dhe autentikimin me fjalëkalim.

## Përdorimi dhe ndërfaqet

```rust
//! Shembull i analizimit të objektivit në distancë, leximit të rregullave të konfigurimit të OpenSSH-së, eskapimit të komandave në distancë dhe inicializimit të `SshTarget`.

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

### Analizimi i objektivit në distancë

`parse_remote_spec` analizon formatet `user@host:path`, `[ipv6]:path` dhe `ssh://`. `SshTarget` ndërthur `~/.ssh/config` (përfshirë `ProxyJump` dhe `RequestTTY`) me parametrat e mbivendosjes nga linja e komandës për të gjeneruar objektivin përfundimtar të lidhjes.

### Klienti SSH dhe kanali i ekzekutimit

`SshClient` përdor rrjedhat TCP asinkrone të `hio` për të përfunduar dorëzimin e transmetimit dhe mbështet skedarët e çelësave, `ssh-agent` ose autentikimin me fjalëkalim (dalja `Debug` e `SshAuthConfig` i maskon plotësisht të dhënat; kur seanca shkatërrohet, fshihen materialet e çelësave AEAD, `Poly1305` dhe `PadRng`).

`SshExecChannel` hap një kanal ekzekutimi në distancë mbi një lidhje të vetme dhe lexon/shkruan dydrejtimësisht rrjedhat standarde sipas dritareve të byte-ave; mbështet `ProxyJump` me shumë hapa në mënyrë iterative (me një kufi thellësie prej 8) dhe rrotullimin aktiv të çelësave KEX nga klienti, i nxitur sipas byte-ave të transmetuar ose kohëzgjatjes. Nën strict-KEX, numri i rendit rivendoset dhe zgjon detyrat në pritje. Aktivizimi i veçorisë `test-util` mundëson eksportimin e një zëvendësuesi testues të ripërdorshëm, `MockSshServer`.

### Kanali i kontrollit

- `SshControlChannel`: krijon një `ControlChannel` mbi një `SshExecChannel` të autentikuar, lexon kuadron hyrës `MPCTL1\n` dhe dërgon/merr mesazhe kontrolli [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) me paraefiks gjatësie; kur skedari i ekzekutueshëm mungon në distancë (kodi i daljes 127), kthen një gabim me udhëzime për instalimin.
- `StdioControlChannel`: implementim në anën e shërbimit, i cili përdor tubacione hyrjeje-daljeje standarde për të dërguar/marrë mesazhe kontrolli [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) me paraefiks 4-byte-sh në rendin e byte-ave të mëdhenj.

### Politika e çelësave të hostit

`HostKeyPolicy` kontrollon sjelljen e verifikimit të nënshkrimeve të `~/.ssh/known_hosts`: `Strict` kërkon përputhje të saktë, `AcceptNew` beson për herë të parë dhe e shkruan, ndërsa `Insecure` e anashkalon verifikimin.
