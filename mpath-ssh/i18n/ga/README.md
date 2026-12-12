# Tarchanadh d'aghaidh rialaithe i bhfad

Cuirtear `mpath-ssh` i bhfeidhm ar stac phrótacail SSHv2 díreach ar an gclár rith asioncronach `hio`, gan brath ar phróiseas fo-`ssh` seachtrach ná ar `tokio`. Is féidir leis freastalaí a thosú ar an bhfásach, agus comharthaí rialaithe [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) a sheoladh trí na sreafaí ionchúir agus aschuir chaighdeánacha.

Tacaítear le malartú eochrach `curve25519-sha256`, le criptiú deimhnithe `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` agus `aes128-gcm@openssh.com`, le coimeád OpenSSH agus bailíú óstáin `known_hosts`, agus le `ssh-agent`, comhaid eochrach agus deimhniú pasfhocail.

## Úsáid agus comhéadain

```rust
//! Léiríonn sé parsáil sprioc fhoircinn, rialacha cumraimh OpenSSH a léamh, orduithe fhoircinn a sheachad, agus `SshTarget` a thosú.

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

### Parsáil sprioc fhoircinn

Parsálann `parse_remote_spec` foirmeacha `user@host:path`, `[ipv6]:path` agus `ssh://`. Cuireann `SshTarget` `~/.ssh/config` (lena n-áirítear `ProxyJump` agus `RequestTTY`) agus paraiméadair sáraíochta líne-orduithe le chéile chun an sprioc cheangail deiridh a ghiniúint.

### Cliant SSH agus sáinn chur i ngleí

Déanann `SshClient` lámhdhrèacht tarchuir trí shruth TCP asioncronach `hio`, agus tacaíonn sé le comhaid eochrach, `ssh-agent` nó deimhniú pasfhocail (scudhtar amach go hiomlán aschur `Debug` de `SshAuthConfig`, agus nuair a scriostar seisiún, nialaítear ábhar eochrach AEAD, `Poly1305` agus `PadRng`).

Oscalaíonn `SshExecChannel` sáinn chur i ngleí fhoircinn ar aon cheangal amháin, agus léann agus scríobhann sé go dhá-threo sna sreafaí chaighdeánacha de réir fhionnaog bhaithe; tacaíonn sé le `ProxyJump` ilgheobhach (uas-dhomhain 8) agus le hathrú eochrach KEX gníomhach ón gcliant, a spreagtar de réir bhaitheanna tarchuir nó faoibhreis. Faoi strict-KEX, athshocraítear na huimhreacha seicheimh agus cionnaítear na tascanna atá ag fanacht. Má chuirtear an saintréith `test-util` ar siúl, is féidir leagan tástála `MockSshServer` atá in-athúsáid a easbháil.

### Sáinn rialaithe

- `SshControlChannel`: ar `SshExecChannel` atá deimhnithe, cuirtear `ControlChannel` ar bun, léitear fráma tosaigh `MPCTL1\n`, agus seoltar agus glactar teachtaireachtaí rialaithe [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) le réamhfhocail fad; nuair atá comhad in-rith ar iarraidh ar an bhfásach (cód éalaithe 127), fíreann earráid le leideanna suiteála.
- `StdioControlChannel`: cur i bhfeidhm ar thaobh an fhreastalaí, bunaithe ar phíobáin ionchúir agus aschuir chun teachtaireachtaí rialaithe [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) le réamhfhocla fad 4 bhité mórchinn a sheoladh agus a fhaighinn.

### Beartas eochair óstáin

`HostKeyPolicy` rialaíonn an iompar fíorúínis a dhéanann `~/.ssh/known_hosts`: `Strict` chun comhfhreagras docht a dhéanamh, `AcceptNew` chun muinín a ghlacadh den chéad uair agus a scríobh isteach, agus `Insecure` chun an fíorú a scipeáil.
