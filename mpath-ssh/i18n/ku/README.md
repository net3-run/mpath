# Veguhastina rûyê kontrola dûr

`mpath-ssh` rasterast li ser platforma asînkrona `hio` pêkhateya protokola SSHv2 pêk tîne, bêyî ku bi subproseke `ssh` ya derveyî an `tokio` ve girêdayî be. Ew dikare xizmetkar li aliyê dûr ve dest pê bike û bi rêya têketin û derketina standardê nîşanên kontrolê yên [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) veguhezîne.

`curve25519-sha256` ji bo guherandina mifteyan, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` û `aes128-gcm@openssh.com` ji bo şîfrekirina piştrastkirî, mîhengên OpenSSH û piştrastkirina hosteyan bi `known_hosts`, herwiha `ssh-agent`, pelên mifteyan û piştrastkirina bi şîfreyê piştgirî dike.

## Bikaranîn û navgîn

```rust
//! Nimûneya şîrovekirina armancê dûr, xwendina rêzikên mîhengên OpenSSH, xilas-kirina fermanên dûr û destpêkirina `SshTarget`.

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

### Şîrovekirina armancê dûr

`parse_remote_spec` formên `user@host:path`, `[ipv6]:path` û `ssh://` şîrove dike. `SshTarget` bi kombînekirina `~/.ssh/config` (bi `ProxyJump` û `RequestTTY` re) û parametreyên serdestkirinê yên xeta fermanê, armaca dawî ya girêdanê çêdike.

### Mijûlkarê SSH û kanala pêkanînê

`SshClient` li ser bingeha herikîna TCP ya asînkrona `hio` peymana veguhastinê temam dike û piştgirî dide pelên mifteyan, `ssh-agent` an şîfreyê (derana `Debug` a `SshAuthConfig` hemû agahiyên hestiyar paqij dike; dema ku danûstandin tê tune kirin, maddiyên mifteyên AEAD, `Poly1305` û `PadRng` wekî sifir tên kirin).

`SshExecChannel` li ser girêdanekê yekane kanala pêkanîna dûr vedike û herikînên standard bi awayekî dualî li gorî pencereya byteyan dixwîne û dinivîse; piştgirî dide `ProxyJump`-a gelek-qonaxî ya dubarebar (sînorê kûrahiyê 8) û guherandina mifteyên KEX a ji aliyê xerîdar ve, ku bi byteyên veguhastî an demê ve tê tetbîqkirin. Di rewşa strict-KEX de, hejmarên rêzê tên sifirkirin û karên li bendê tên hişyarkirin. Bi çalak kirina taybetmendiya `test-util` re, dikare `MockSshServer`-a ceribandinê ya ji nû ve bikaranînbar were derxistin.

### Kanala kontrolê

- `SshControlChannel`: li ser `SshExecChannel`-a piştrastkirî `ControlChannel` ava dike, çarçoveya pêşeng a `MPCTL1\n` dixwîne û peyamên kontrolê yên [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) bi pêşengê dirêjahiyê dişîne û distîne; dema ku pelê pêkanbar li aliyê dûr tune be (koda derketinê 127), xeletiya daxwaza sazkirinê vedigere.
- `StdioControlChannel`: pêkanîna aliyê xizmetkar e ku li ser bingeha boriyên têketin û derketina standardê, peyamên kontrolê yên [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) bi pêşengê dirêjahiyê yê 4-byteyî yê big-endian dişîne û distîne.

### Stratejiya mifteya hosteyan

`HostKeyPolicy` awayê piştrastkirina îmzeya `~/.ssh/known_hosts` kontrol dike: `Strict` bi awayekî hişk lihevhatinê dike, `AcceptNew` cara yekem bawerî dide û dinivîse, `Insecure` jî piştrastkirinê derbas dike.
