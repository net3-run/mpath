# يىراق مەنزىل كونترول قاتلىمىنىڭ ئۆتكۈزۈش قىسمى

`mpath-ssh` `hio` ئاسىنخرون ئىجرا مۇھىتىدا بىۋاسىتە SSHv2 پروتوكول يىغىندىسىنى ئەمەلگە ئاشۇرىدۇ، سىرتقى `ssh` قوشۇمچە جەريانغا ياكى `tokio` غا تايانمايدۇ. ئۇ يىراق مەنزىلدە مۇلازىمەتچىنى قوزغىتىپ، ئۆلچەملىك كىرگۈزۈش-چىقىرىش ئارقىلىق [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) كونترول سىگناللىرىنى يەتكۈزەلەيدۇ.

`curve25519-sha256` ئاچقۇچ ئالماشتۇرۇشنى، `chacha20-poly1305@openssh.com`، `aes256-gcm@openssh.com` ۋە `aes128-gcm@openssh.com` دەلىللەش شىفرلاشلىرىنى، OpenSSH تەڭشەكلىرى بىلەن `known_hosts` مېھمان ماشىنا دەلىللەشنى، شۇنداقلا `ssh-agent`، ئاچقۇچ ھۆججەتلىرى ۋە پارول دەلىللەشنى قوللايدۇ.

## ئىشلىتىش ۋە ئارايۈز

```rust
//! يىراق مەنزىل نىشانىنى تەھلىل قىلىش، OpenSSH تەڭشەك قائىدىلىرىنى ئوقۇش، يىراق مەنزىل بۇيرۇقىنى قاچىلاش ۋە `SshTarget` نى قۇرۇشنى كۆرسىتىدۇ.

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

### يىراق مەنزىل نىشانىنى تەھلىل قىلىش

`parse_remote_spec` `user@host:path`، `[ipv6]:path` ۋە `ssh://` شەكىللىرىنى تەھلىل قىلىدۇ. `SshTarget` `~/.ssh/config` (ئىچىدە `ProxyJump` ۋە `RequestTTY` بار) بىلەن بۇيرۇق قاتارىدىكى ئورۇن باسما پارامېتىرلارنى بىرلەشتۈرۈپ، ئاخىرقى ئۇلىنىش نىشانىنى ھاسىل قىلىدۇ.

### SSH خېرىدارى ۋە ئىجرا قانىلى

`SshClient` `hio` نىڭ ئاسىنخرون TCP ئېقىمىغا تايىنىپ ئۆتكۈزۈش مۇراجىئەتلىشىشىنى تاماملايدۇ؛ ئاچقۇچ ھۆججەتلىرى، `ssh-agent` ياكى پارول دەلىللەشنى قوللايدۇ (`SshAuthConfig` نىڭ `Debug` چىقىرىش نەتىجىسىدە بارلىق مەخپىي ئۇچۇرلار ماسكىلىنىدۇ؛ سىياسەت ھالاك قىلىنغاندا AEAD، `Poly1305` ۋە `PadRng` ئاچقۇچ ماتېرىياللىرى نۆلگە تەڭلەندۈرۈلىدۇ).

`SshExecChannel` بىرلا ئۇلىنىشتا يىراق مەنزىل ئىجرا قانىلىنى ئېچىپ، بايتلىق كۆزنەك ئۇسۇلىدا ئۆلچەملىك ئېقىملارنى ئىككى تەرەپلىمە ئوقۇش-يېزىشنى ئەمەلگە ئاشۇرىدۇ؛ تەكرارلىنىدىغان كۆپ باسقۇچلۇق `ProxyJump` نى (چوڭقۇرلۇق چېكى 8) ۋە ئۆتكۈزۈلگەن بايت سانى ياكى ۋاقىت ئاساسىدا خېرىدار تەرىپىدىن باشلىنىدىغان KEX ئاچقۇچىنى يېڭىلاشنى قوللايدۇ؛ strict-KEX ھالىتىدە نومۇر قايتا تەڭلەندۈرۈلۈپ، كۈتۈۋاتقان ۋەزىپىلەر قوزغىتىلىدۇ. `test-util` ئالاھىدىلىكىنى قوزغىتىش ئارقىلىق قايتا ئىشلىتىشكە بولىدىغان `MockSshServer` سىناق قوشماچىسىنى چىقىرىۋەتكىلى بولىدۇ.

### كونترول قانىلى

- `SshControlChannel`: دەلىللەنگەن `SshExecChannel` ئۈستىدە `ControlChannel` قۇرۇپ، `MPCTL1\n` ئالدىڭقى رامكىسىنى ئوقۇيدۇ ھەمدە ئۇزۇنلۇقى ئالدىن بەلگىلەنگەن [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) كونترول خەۋەرلىرىنى يوللايدۇ-قوبۇل قىلىدۇ؛ يىراق مەنزىلدە ئىجرا قىلىدىغان ھۆججەت يوق بولسا (چىقىش كودى 127)، قاچىلاش ئۇقتۇرۇشى خاتالىقىنى قايتۇرىدۇ.
- `StdioControlChannel`: مۇلازىمەتچى تەرەپتىكى ئەمەلگە ئاشۇرۇش بولۇپ، ئۆلچەملىك كىرگۈزۈش-چىقىرىش قۇۋۇرىقى ئارقىلىق 4 بايتلىق چوڭ تەرەپلىك ئۇزۇنلۇق ئالدىن سۆزى بار [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) كونترول خەۋەرلىرىنى يوللايدۇ-قوبۇل قىلىدۇ.

### مېھمان ماشىنا ئاچقۇچى سىياسىتى

`HostKeyPolicy` `~/.ssh/known_hosts` نىڭ ئىمزا دەلىللەش ھەرىكىتىنى كونترول قىلىدۇ: `Strict` قەتئىي ماسلاشتۇرىدۇ، `AcceptNew` تۇنجى قېتىم ئىشەنگەن ھالدا خاتىرىگە يازىدۇ، `Insecure` دەلىللەشنى ئاتلاپ ئۆتىدۇ.
