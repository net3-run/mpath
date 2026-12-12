# दूरस्थ नियंत्रण पृष्ठभागाचे ट्रान्समिशन

`mpath-ssh` हे `hio` अॅसिंक्रोनस रनटाइमवर थेट SSHv2 प्रोटोकॉल स्टॅक कार्यान्वित करते; ते बाह्य `ssh` सबप्रोसेस किंवा `tokio` वर अवलंबून नसते. ते दूरस्थ यंत्रावर सर्व्हर सुरू करू शकते आणि मानक इनपुट-आउटपुटद्वारे [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) नियंत्रण सिग्नलिंग पाठवू शकते.

`curve25519-sha256` की एक्सचेंज, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` आणि `aes128-gcm@openssh.com` ऑथेंटिकेटेड एन्क्रिप्शन, OpenSSH कॉन्फिगरेशन व `known_hosts` होस्ट पडताळणी तसेच `ssh-agent`, की फाइल आणि पासवर्ड ऑथेंटिकेशन यांना समर्थन देते.

## वापर आणि इंटरफेस

```rust
//! दूरस्थ लक्ष्य विश्लेषण करणे, OpenSSH कॉन्फिगरेशन नियम वाचणे, दूरस्थ कमांड एस्केप करणे आणि `SshTarget` इनिशियलाइझ करणे यांचे प्रात्यक्षिक उदाहरण.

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

### दूरस्थ लक्ष्य विश्लेषण

`parse_remote_spec` हे `user@host:path`, `[ipv6]:path` आणि `ssh://` स्वरूपे विश्लेषण करते. `SshTarget` हे `~/.ssh/config`मधील नियम (`ProxyJump` आणि `RequestTTY` समावेशित) व कमांड-लाइन ओव्हरराइड पॅरामीटर एकत्र करून अंतिम कनेक्शन लक्ष्य तयार करते.

### SSH क्लायंट आणि अंमलबजावणी चॅनेल

`SshClient` हे `hio` अॅसिंक्रोनस TCP स्ट्रीमवर आधारित ट्रान्समिशन हँडशेक पूर्ण करते. ते की फाइल, `ssh-agent` किंवा पासवर्ड ऑथेंटिकेशनला समर्थन देते (`SshAuthConfig`चा `Debug` आउटपुट पूर्णपणे डीसेंसिटाइझ केलेला असतो; सेशन नष्ट होताना AEAD, `Poly1305` आणि `PadRng` की मटेरियल शून्य केले जाते).

`SshExecChannel` हे एकाच कनेक्शनवर दूरस्थ अंमलबजावणी चॅनेल उघडते आणि बाइट-विंडोच्या आधारे मानक स्ट्रीमवर द्विदिश वाचन-लेखन करते; ते पुनरावृत्तीपूर्ण मल्टी-हॉप `ProxyJump` (कमाल खोली 8) तसेच ट्रान्समिट केलेल्या बाइट्स किंवा कालावधीनुसार क्लायंट-सक्रिय KEX की रोटेशनला समर्थन देते. strict-KEX मोडमध्ये क्रमांक रीसेट होतात आणि प्रतीक्षा करत असलेल्या टास्क्स सक्रिय होतात. `test-util` फीचर सक्रिय केल्यास पुनर्वापरयोग्य `MockSshServer` चाचणी स्टब एक्सपोर्ट करता येते.

### नियंत्रण चॅनेल

- `SshControlChannel`: प्रमाणित `SshExecChannel`वर `ControlChannel` स्थापित करते, `MPCTL1\n` प्रीफिक्स फ्रेम वाचते आणि लांबी-प्रीफिक्सयुक्त [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) नियंत्रण संदेश पाठवते-प्राप्त करते; दूरस्थ यंत्रावर अंमलबजावणीय फाइल नसल्यास (एक्झिट कोड 127) इंस्टॉलेशन सूचना त्रुटी परत मिळते.
- `StdioControlChannel`: सर्व्हर-साइड अंमलबजावणी; हे मानक इनपुट-आउटपुट पाइपवर आधारित असून 4-बाइट बिग-एंडियन लांबी-प्रीफिक्सयुक्त [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) नियंत्रण संदेश पाठवते-प्राप्त करते.

### होस्ट की धोरण

`HostKeyPolicy` हे `~/.ssh/known_hosts`च्या सिग्नेचर पडताळणीचे वर्तन नियंत्रित करते: `Strict` कडक मिलान, `AcceptNew` पहिल्या वेळी विश्वास ठेवून नोंदणी करणे आणि `Insecure` पडताळणी वगळणे.
