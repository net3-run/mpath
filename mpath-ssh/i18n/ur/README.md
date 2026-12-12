# ریموٹ کنٹرول فیس ٹرانسمیشن

`mpath-ssh` `hio` ایسینکرونس رن ٹائم پر براہِ راست SSHv2 پروٹوکول اسٹیک نافذ کرتا ہے، اور بیرونی `ssh` سب پراسیس یا `tokio` پر انحصار نہیں کرتا۔ یہ ریموٹ پر سروس کو شروع کر سکتا ہے اور اسٹینڈرڈ ان پٹ/آؤٹ پٹ کے ذریعے [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) کنٹرول سگنلنگ منتقل کر سکتا ہے۔

`curve25519-sha256` کل ایکسچینج، `chacha20-poly1305@openssh.com`، `aes256-gcm@openssh.com` اور `aes128-gcm@openssh.com` تصدیقی انکرپشن، OpenSSH کنفیگریشن اور `known_hosts` ہوسٹ تصدیق، نیز `ssh-agent`، کل فائلز اور پاس ورڈ تصدیق کی حمایت کرتا ہے۔

## استعمال اور انٹرفیس

```rust
//! ریموٹ ٹارگٹ کو پارس کرنے، OpenSSH کنفیگریشن قواعد پڑھنے، ریموٹ کمانڈز کو ایسکیپ کرنے اور `SshTarget` کو انیشلائز کرنے کی نمائش۔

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

### ریموٹ ٹارگٹ پارسنگ

`parse_remote_spec` `user@host:path`، `[ipv6]:path` اور `ssh://` فارمیٹس کو پارس کرتا ہے۔ `SshTarget` `~/.ssh/config` (جس میں `ProxyJump` اور `RequestTTY` شامل ہیں) اور کمانڈ لائن اوور رائڈ پیرامیٹرز کو ملا کر حتمی کنیکشن ٹارگٹ تیار کرتا ہے۔

### SSH کلائنٹ اور ایگزیکیوشن چینل

`SshClient` `hio` کے ایسینکرونس TCP اسٹریم کی بنیاد پر ٹرانسمیشن ہینڈ شیک مکمل کرتا ہے، اور کل فائلز، `ssh-agent` یا پاس ورڈ تصدیق کی حمایت کرتا ہے (`SshAuthConfig` کے `Debug` آؤٹ پٹ میں مکمل سنسٹائزیشن کی جاتی ہے؛ سیشن ختم ہونے پر AEAD، `Poly1305` اور `PadRng` کل میٹیریل صفر کر دیا جاتا ہے)۔

`SshExecChannel` ایک ہی کنیکشن پر ریموٹ ایگزیکیوشن چینل کھولتا ہے اور بائٹ ونڈو کے مطابق اسٹینڈرڈ اسٹریمز کو دو طرفہ پڑھتا اور لکھتا ہے؛ تکراری متعدد ہاپس والے `ProxyJump` (زیادہ سے زیادہ 8 گہرائی) اور ٹرانسمٹ کیے گئے بائٹس یا وقت کی بنیاد پر کلائنٹ کی جانب سے فعال KEX کل روٹیشن کی حمایت کرتا ہے۔ strict-KEX کے تحت سیریل نمبر دوبارہ ترتیب دیے جاتے ہیں اور انتظار میں موجود ٹاسکس کو جاگایا جاتا ہے۔ `test-util` فیچر فعال کرنے سے قابلِ اعادہ `MockSshServer` ٹیسٹ سٹب ایکسپورٹ کیا جا سکتا ہے۔

### کنٹرول چینل

- `SshControlChannel`: تصدیق شدہ `SshExecChannel` پر `ControlChannel` قائم کرتا ہے، `MPCTL1\n` ابتدائی فریم پڑھتا ہے، اور لمبائی کے پریفکس والے [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) کنٹرول میسجز بھیجتا اور وصول کرتا ہے؛ اگر ریموٹ پر قابلِ اجرا فائل موجود نہ ہو (آؤٹ کولڈ کوڈ 127)، تو انسٹالیشن پرامپٹ ایرر واپس کیا جاتا ہے۔
- `StdioControlChannel`: سروس سائیڈ پر نفاذ، جو اسٹینڈرڈ ان پٹ/آؤٹ پٹ پائپس کی بنیاد پر 4 بائٹس بگ اینڈین لمبائی پریفکس والے [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) کنٹرول میسجز بھیجتا اور وصول کرتا ہے۔

### ہوسٹ کل پالیسی

`HostKeyPolicy` `~/.ssh/known_hosts` کی سگنیچر تصدیق کے طرزِ عمل کو کنٹرول کرتا ہے: `Strict` سخت مطابقت، `AcceptNew` پہلی بار اعتماد اور فائل میں درج کرنا، اور `Insecure` تصدیق کو نظرانداز کرنا۔
