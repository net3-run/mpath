# रिमोट कंट्रोल प्लेन ट्रांसमिशन

`mpath-ssh` `hio` एसिंक्रोनस रनटाइम पर SSHv2 प्रोटोकॉल स्टैक को सीधे कार्यान्वयन करता है, बिना किसी बाहरी `ssh` सबप्रोसेस या `tokio` पर निर्भर किए। यह रिमोट पर सर्वर शुरू कर सकता है और मानक इनपुट-आउटपुट के माध्यम से [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) कंट्रोल सिग्नलिंग का संचार कर सकता है।

`curve25519-sha256` की एक्सचेंज, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` और `aes128-gcm@openssh.com` ऑथेंटिकेटेड एन्क्रिप्शन, OpenSSH कॉन्फ़िगरेशन और `known_hosts` होस्ट सत्यापन, साथ ही `ssh-agent`, की फ़ाइल और पासवर्ड ऑथेंटिकेशन का समर्थन उपलब्ध है।

## उपयोग और इंटरफ़ेस

```rust
//! रिमोट टारगेट पार्स करना, OpenSSH कॉन्फ़िगरेशन नियम पढ़ना, रिमोट कमांड एस्केप करना और `SshTarget` इनिशियलाइज़ करना — इनका प्रदर्शन।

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

### रिमोट टारगेट पार्सिंग

`parse_remote_spec` `user@host:path`, `[ipv6]:path` और `ssh://` प्रारूपों को पार्स करता है। `SshTarget` `~/.ssh/config` (`ProxyJump` और `RequestTTY` सहित) तथा कमांड-लाइन ओवरराइड पैरामीटर को मिलाकर अंतिम कनेक्शन टारगेट उत्पन्न करता है।

### SSH क्लाइंट और एक्ज़ीक्यूशन चैनल

`SshClient` `hio` एसिंक्रोनस TCP स्ट्रीम के आधार पर ट्रांसमिशन हैंडशेक पूर्ण करता है, और की फ़ाइल, `ssh-agent` या पासवर्ड ऑथेंटिकेशन का समर्थन करता है (`SshAuthConfig` का `Debug` आउटपुट पूर्णतः सेंसिटिव डेटा छिपा देता है; सेशन नष्ट होने पर AEAD, `Poly1305` और `PadRng` की मटेरियल ज़ीरो कर दी जाती है)।

`SshExecChannel` एक ही कनेक्शन पर रिमोट एक्ज़ीक्यूशन चैनल खोलता है और बाइट-विंडो के अनुसार मानक स्ट्रीम को द्विदिशीय रूप से पढ़ता-लिखता है; इटरेटिव मल्टी-हॉप `ProxyJump` (अधिकतम गहराई 8) और ट्रांसमिटेड बाइट्स या अवधि से ट्रिगर होने वाले क्लाइंट-इनिशिएटेड KEX की रोटेशन का समर्थन करता है; strict-KEX मोड में सीक्वेंस नंबर रीसेट होता है और प्रतीक्षारत टास्क जागते हैं। `test-util` फ़ीचर सक्षम करने पर पुन: प्रयोज्य `MockSshServer` टेस्ट डमी एक्सपोर्ट किया जा सकता है।

### कंट्रोल चैनल

- `SshControlChannel`: प्रमाणित `SshExecChannel` पर `ControlChannel` स्थापित करता है, `MPCTL1\n` प्रीफ़िक्स फ्रेम पढ़ता है, और लंबाई-प्रीफ़िक्स वाले [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) कंट्रोल मैसेज भेज-प्राप्त करता है; रिमोट पर एक्जीक्यूटेबल फ़ाइल अनुपस्थित (एग्ज़िट कोड 127) होने पर इंस्टॉलेशन प्रॉम्प्ट त्रुटि लौटाता है।
- `StdioControlChannel`: सर्वर-साइड कार्यान्वयन, जो स्टैंडर्ड इनपुट-आउटपुट पाइप के माध्यम से 4-बाइट बिग-एंडियन लंबाई-प्रीफ़िक्स वाले [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) कंट्रोल मैसेज भेज-प्राप्त करता है।

### होस्ट की पॉलिसी

`HostKeyPolicy` `~/.ssh/known_hosts` के सिग्नेचर सत्यापन व्यवहार को नियंत्रित करता है: `Strict` सख़्त मिलान करता है, `AcceptNew` पहली बार भरोसा करके लिखता है, और `Insecure` सत्यापन छोड़ देता है।
