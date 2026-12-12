# Հեռավոր կառավարման հարթության տրանսպորտ

`mpath-ssh`-ը `hio` ասինխրոն ռանթայմի վրա ուղղակիորեն իրականացնում է SSHv2 արձանագրային կույտը՝ առանց արտաքին `ssh` ենթապրոցեսի կամ `tokio`-ի կախվածության։ Այն կարող է հեռավոր կողմում բարձրացնել սերվերը և ստանդարտ մուտք/ելքի միջոցով փոխանցել [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) կառավարման ազդանշանները։

Աջակցում է `curve25519-sha256` բանալիների փոխանակմանը, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` և `aes128-gcm@openssh.com` նույնականացված գաղտնագրմանը, OpenSSH կոնֆիգուրացիային և `known_hosts` հոսթի ստուգմանը, ինչպես նաև `ssh-agent`-ին, բանալու ֆայլերին և գաղտնաբառով նույնականացմանը։

## Օգտագործում և ինտերֆեյս

```rust
//! Ցուցադրում է հեռավոր թիրախի վերլուծում, OpenSSH կոնֆիգուրացիայի կանոնների ընթերցում, հեռավոր հրամանի էսկեյփում և `SshTarget`-ի սկզբնավորում։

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

### Հեռավոր թիրախի վերլուծում

`parse_remote_spec`-ը վերլուծում է `user@host:path`, `[ipv6]:path` և `ssh://` ձևերը։ `SshTarget`-ը համադրում է `~/.ssh/config`-ը (ներառյալ `ProxyJump` և `RequestTTY`) և հրամանի տողի վերասահմանող պարամետրերը՝ գեներացնելով վերջնական միացման թիրախը։

### SSH հաճախորդ և կատարման ալիք

`SshClient`-ը `hio` ասինխրոն TCP հոսքերի հիման վրա ավարտում է տրանսպորտի ձեռքսեղմումը՝ աջակցելով բանալու ֆայլերով, `ssh-agent`-ով կամ գաղտնաբառով նույնականացմանը (`SshAuthConfig`-ի `Debug` ելքն ամբողջությամբ քողարկված է, իսկ սեսիայի ոչնչացման ժամանակ AEAD-ի, `Poly1305`-ի և `PadRng`-ի բանալային նյութը զրոյացվում է)։

`SshExecChannel`-ը մեկ միացման վրա բացում է հեռավոր կատարման ալիք՝ բայթային պատուհանով երկկողմանի ընթերցելով և գրելով ստանդարտ հոսքերը. աջակցում է կրկնվող բազմահոպ `ProxyJump`-ի (առավելագույն խորությունը՝ 8) և փոխանցված բայթերով կամ տևողությամբ հրահրվող հաճախորդի ակտիվ KEX բանալիների ռոտացիայի։ strict-KEX-ի դեպքում հաջորդականության համարները վերակայվում են և արթնացվում են սպասող առաջադրանքները։ `test-util` հատկությունը միացնելիս հնարավոր է արտահանել վերաօգտագործվող `MockSshServer` թեստային փոխարինիչ։

### Կառավարման ալիք

- `SshControlChannel`․ արդեն նույնականացված `SshExecChannel`-ի վրա ստեղծում է `ControlChannel`, կարդում է `MPCTL1\n` նախաբանային կադրը, փոխանակում է երկարությամբ նախածանցված [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) կառավարման հաղորդագրություններ. երբ հեռավոր կողմում բացակայում է կատարվող ֆայլը (ելքի կոդ՝ 127), վերադարձնում է տեղադրման հուշումով սխալ։
- `StdioControlChannel`․ սերվերի կողմի իրականացում, որը ստանդարտ մուտք/ելքի խողովակների հիման վրա փոխանակում է 4 բայթանոց big-endian երկարության նախածանցով [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) կառավարման հաղորդագրություններ։

### Հոսթի բանալու քաղաքականություն

`HostKeyPolicy`-ն կառավարում է `~/.ssh/known_hosts`-ի ստորագրության ստուգման վարքը․ `Strict`-ը խիստ համապատասխանեցում է, `AcceptNew`-ը առաջին անգամ վստահում և գրում է, `Insecure`-ը բաց է թողնում ստուգումը։
