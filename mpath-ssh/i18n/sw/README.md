# Uhamishaji wa uso wa udhibiti wa mbali

`mpath-ssh` inatekeleza moja kwa moja safu ya protokoli ya SSHv2 juu ya jukwaa la utendaji la asinkroni la `hio`, bila kutegemea sub-prosesi ya nje ya `ssh` wala `tokio`. Inaweza kuanzisha seva upande wa mbali na kupitisha ishara za udhibiti za [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) kupitia ingizo na toleo sanifu.

Inaunga mkono ubadilishanaji wa ufunguo wa `curve25519-sha256`, usimbaji uliothibitishwa wa `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` na `aes128-gcm@openssh.com`, usanidi wa OpenSSH na uthibitishaji wa hosti wa `known_hosts`, pamoja na `ssh-agent`, faili za ufunguo na uthibitishaji kwa nenosiri.

## Matumizi na vizio

```rust
//! Onyesho la kuchanganua lengo la mbali, kusoma kanuni za usanidi wa OpenSSH, kufanya escape ya amri za mbali na kuanzisha `SshTarget`.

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

### Uchanganuzi wa malengo ya mbali

`parse_remote_spec` huchanganua maumbo ya `user@host:path`, `[ipv6]:path` na `ssh://`. `SshTarget` huchanganya `~/.ssh/config` (ikiwemo `ProxyJump` na `RequestTTY`) na vigezo vinavyozidi kutoka kwenye mstari wa amri ili kutoa lengo la mwisho la muunganisho.

### Mteja wa SSH na njia ya utekelezaji

`SshClient` hutumia mtiririko wa TCP wa asinkroni wa `hio` kukamilisha mikubaliano ya uhamishaji, na kuunga mkono uthibitishaji kwa faili ya ufunguo, `ssh-agent` au nenosiri (toleo la `Debug` la `SshAuthConfig` hufuta maeleko yote; wakati wa kuangusha kikao, vitu vya ufunguo vya AEAD, `Poly1305` na `PadRng` hutolewa sifuri).

`SshExecChannel` hufungua njia ya utekelezaji wa mbali kwenye muunganisho mmoja na kusoma na kuandika mitiririko sanifu pande zote kwa kutumia dirisha la byte; inaunga mkono `ProxyJump` ya hatua nyingi (kikomo cha kina ni 8) na kubadilisha ufunguo wa KEX kwa kichocheo cha mteja baada ya byte fulani za uhamishaji au muda fulani; katika hali ya strict-KEX, nambari za mpangilio hurekebishwa na kuanzisha majukumu yanayosubiri. Uwekaji wazi wa kipengele cha `test-util` hutoa `MockSshServer` inayoweza kutumiwa tena kama mbadala wa majaribio.

### Njia ya udhibiti

- `SshControlChannel`: Huanzisha `ControlChannel` juu ya `SshExecChannel` iliyothibitishwa, husoma fremu ya mwanzo ya `MPCTL1\n` na kutuma na kupokea ujumbe wa udhibiti wa [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) wenye kiambishi cha urefu; ikiwa faili inayoweza kutekelezwa haipo upande wa mbali (msimbo wa kutoka 127), hurejesha hitilafu yenye maelekezo ya kuifunga.
- `StdioControlChannel`: Utekelezaji wa seva unaojenga na kutumia mabomba ya ingizo na toleo sanifu kutuma na kupokea ujumbe wa udhibiti wa [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) wenye kiambishi cha urefu cha byte 4 cha mpangilio mkubwa.

### Sera za ufunguo wa hosti

`HostKeyPolicy` hudhibiti mwenendo wa uthibitishaji wa saini wa `~/.ssh/known_hosts`: `Strict` hulinganisha kwa ukali, `AcceptNew` hukubali kwa mara ya kwanza na kuandika, huku `Insecure` ikiruka uthibitishaji.
