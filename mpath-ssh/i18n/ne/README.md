# दूरस्थ नियन्त्रण सतह प्रसारण

`mpath-ssh` ले `hio` एसिङ्क्रोनस रनटाइममै सिधै SSHv2 प्रोटोकल स्ट्याक कार्यान्वयन गर्छ, बाह्य `ssh` सबप्रोसेस वा `tokio` मा निर्भर हुँदैन। यसले दूरस्थ पक्षमा सर्भर सुरु गर्न सक्छ र मानक इनपुट–आउटपुटमार्फत [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) नियन्त्रण सङ्केतन पठाउँछ।

यसले `curve25519-sha256` कुञ्जी विनिमय, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` र `aes128-gcm@openssh.com` प्रमाणीकृत एन्क्रिप्सन, OpenSSH कन्फिगरेसन र `known_hosts` होस्ट प्रमाणीकरण, साथै `ssh-agent`, कुञ्जी फाइल र पासवर्ड प्रमाणीकरण समर्थन गर्छ।

## प्रयोग र इन्टरफेस

```rust
//! दूरस्थ लक्ष्य विश्लेषण, OpenSSH कन्फिगरेसन नियम पढ्ने, दूरस्थ कमान्ड एस्केप गर्ने र `SshTarget` इनिसियलाइज गर्ने देखाउने उदाहरण।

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

`parse_remote_spec` ले `user@host:path`, `[ipv6]:path` र `ssh://` ढाँचाहरू विश्लेषण गर्छ। `SshTarget` ले `~/.ssh/config` (`ProxyJump` र `RequestTTY` सहित) र कमान्ड-लाइन ओभरराइड प्यारामिटरहरू मिलाएर अन्तिम कनेक्सन लक्ष्य तयार गर्छ।

### SSH क्लाइन्ट र निष्पादन च्यानल

`SshClient` ले `hio` एसिङ्क्रोनस TCP स्ट्रिममा आधारित ट्रान्सपोर्ट ह्यान्डसेक पूरा गर्छ र कुञ्जी फाइल, `ssh-agent` वा पासवर्ड प्रमाणीकरण समर्थन गर्छ (`SshAuthConfig` को `Debug` आउटपुटमा सम्पूर्ण संवेदनशील जानकारी मास्क गरिन्छ, सेसन नष्ट हुँदा AEAD, `Poly1305` र `PadRng` कुञ्जी सामग्री शून्य पारिन्छ)।

`SshExecChannel` ले एउटै कनेक्सनमा दूरस्थ निष्पादन च्यानल खोल्छ र बाइट विन्डोअनुसार मानक स्ट्रिम दुवै दिशामा पढ्छ–लेख्छ; यसले पुनरावृत्ति हुने बहु-हप `ProxyJump` (अधिकतम गहिराइ 8) र ट्रान्सफर भएका बाइट वा अवधिका आधारमा क्लाइन्टले सक्रिय रूपमा गर्ने KEX कुञ्जी परिवर्तन समर्थन गर्छ, strict-KEX अवस्थामा क्रम नम्बर रिसेट भई पर्खिरहेका कार्यहरू जगाइन्छन्। `test-util` फिचर सक्षम गर्दा पुनः प्रयोग गर्न सकिने `MockSshServer` परीक्षण स्टब निर्यात गर्न सकिन्छ।

### नियन्त्रण च्यानल

- `SshControlChannel`: प्रमाणीकृत `SshExecChannel` मा `ControlChannel` स्थापना गरी `MPCTL1\n` अग्रगामी फ्रेम पढ्छ र लम्बाइ-प्रिफिक्स भएका [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) नियन्त्रण सन्देशहरू पठाउँछ–प्राप्त गर्छ; दूरस्थ पक्षमा निष्पादनयोग्य फाइल नभएमा (निस्कने कोड 127) इन्स्टल गर्ने सुझावसहितको त्रुटि फर्काउँछ।
- `StdioControlChannel`: सर्भर-पक्ष कार्यान्वयन, जसले मानक इनपुट–आउटपुट पाइपमा आधारित रूपमा 4 बाइट बिग-एन्डियन लम्बाइ-प्रिफिक्स भएका [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) नियन्त्रण सन्देशहरू पठाउँछ–प्राप्त गर्छ।

### होस्ट कुञ्जी नीति

`HostKeyPolicy` ले `~/.ssh/known_hosts` को हस्ताक्षर प्रमाणीकरण व्यवहार नियन्त्रण गर्छ: `Strict` ले कडाइपूर्वक मिलाउँछ, `AcceptNew` ले पहिलो पटक विश्वास गरी लेख्छ, `Insecure` ले प्रमाणीकरण छोड्छ।
