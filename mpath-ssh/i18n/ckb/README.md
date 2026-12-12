# گواستنەوەی ڕووی کۆنترۆڵکردنی دوورمەودا

`mpath-ssh` ڕاستەوخۆ لەسەر پلاتفۆرمی ئەسینکڕۆنی `hio` کۆمەڵەپڕۆتۆکۆلی SSHv2 جێبەجێ دەکات، بێ پشتبەستن بە پرۆسەی لاوەکی `ssh` یان `tokio`. دەتوانێت خزمەتگوزاری لە دوورمەودا هەڵبکێشێت و سیگناڵە کۆنترۆڵییەکانی [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) بە ڕێگەی هاتوچۆی ستانداردی ئامەش/دەرچوون بگوازێتەوە.

پشتگیری لە گۆڕینی کلیلی `curve25519-sha256`، نهێنیکردنی پشتڕاستکردنەوەی `chacha20-poly1305@openssh.com`، `aes256-gcm@openssh.com` و `aes128-gcm@openssh.com`، ڕێکخستنی OpenSSH و پشتڕاستکردنەوەی خانەکان لە `known_hosts`، هەروەها `ssh-agent`، فایلەکانی کلیلی نهێنی و پشتڕاستکردنەوە بە وشەی نهێنی دەکات.

## بەکارهێنان و ڕووکارەکان

```rust
//! نموونەی شیکردنەوەی ئامانجی دوورمەودا، خوێندنەوەی یاساکانی ڕێکخستنی OpenSSH، ئێسکیپکردنی فەرمانە دوورمەوداکان و دەستپێکردنی `SshTarget`.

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

### شیکردنەوەی ئامانجی دوورمەودا

`parse_remote_spec` شێوازەکانی `user@host:path`، `[ipv6]:path` و `ssh://` دەشکێنێتەوە. `SshTarget` بە یەکخستنی `~/.ssh/config` (لەگەڵ `ProxyJump` و `RequestTTY`) و پارامەتەرەکانی سەر هێڵی فەرمان، ئامانجی کۆتایی پەیوەندی دروست دەکات.

### کڕیاری SSH و کەناڵی جێبەجێکردن

`SshClient` بە پشتبەستن بە ڕەوتی TCPی ئەسینکڕۆنی `hio` پێکدادانی گواستنەوە تەواو دەکات و پشتگیری لە فایلەکانی کلیلی نهێنی، `ssh-agent` یان وشەی نهێنی دەکات (دەرچوونی `Debug`ی `SshAuthConfig` هەموو زانیاری هەستیار لێدەبات؛ لە کاتی لەناوبردنی دانوستاندا کلیلی AEAD، `Poly1305` و `PadRng` سفر دەکرێنەوە).

`SshExecChannel` لەسەر پەیوەندییەکی تاک کەناڵی جێبەجێکردنی دوورمەودا دەکاتەوە و بە پێی پەنجەرەی بایت،

### کەناڵی کۆنترۆڵ

- `SshControlChannel` لەسەر `SshExecChannel`ـێکی پشتڕاستکراوەوە `ControlChannel` دروست دەکات، فڕیمی پێشەکیی `MPCTL1\n` دەخوێنێتەوە و پەیامە کۆنترۆڵییەکانی [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) کە پێشەکیی درێژییان هەیە دەنێرێت و وەردەگرێت؛ کاتێک فایلێکی جێبەجێکردن لە لای دووردا بوونی نییە (کۆدی دەرچوون 127) هەڵەی ئاماژە بە دامەزراندن دەگەڕێنێتەوە.
- `StdioControlChannel` جێبەجێکردنی لای خزمەتگوزارە، کە بە پشتبەستن بە پەیپی هاتنەوە و دەرچوونی ستاندارد، پەیامە کۆنترۆڵییەکانی [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) کە پێشەکیی درێژی 4 بایتی بێگەورە-ئەندیان هەیە دەنێرێت و وەردەگرێت.

### سیاسەتی کلیلی میوان

`HostKeyPolicy` ڕەفتاری پشتڕاستکردنەوەی واژۆی `~/.ssh/known_hosts` کۆنترۆڵ دەکات: `Strict` هاوتاکردنی ستوورە، `AcceptNew` بۆ یەکەمجار متمانە دەکات و تۆمەردەست دەکات، `Insecure` پشتڕاستکردنەوەکە پشتگوێ دەخات.
