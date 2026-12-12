# দূৰৱৰ্তী নিয়ন্ত্ৰণ পৃষ্ঠাৰ সঞ্চাৰণ

`mpath-ssh`-এ `hio` অসমকালীন ৰানটাইমৰ ওপৰত পোনপটীয়াকৈ SSHv2 প্ৰ'ট'কল স্টেক বাস্তৱায়ন কৰে, বাহ্যিক `ssh` ছাবপ্ৰচেছ বা `tokio`-ৰ ওপৰত নিৰ্ভৰ নকৰে। ই দূৰৱৰ্তী মেছিনত ছাৰ্ভাৰ আৰম্ভ কৰিব পাৰে আৰু মানক ইনপুট-আউটপুটৰ জৰিয়তে [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) নিয়ন্ত্ৰণ সংকেত প্ৰেৰণ কৰিব পাৰে।

`curve25519-sha256` কী বিনিময়, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` আৰু `aes128-gcm@openssh.com` প্ৰমাণীকৃত এনক্ৰিপচন, OpenSSH কনফিগাৰেচন আৰু `known_hosts` হোষ্ট পৰীক্ষা, লগতে `ssh-agent`, কী ফাইল আৰু পাসৱৰ্ড প্ৰমাণীকৰণক সমৰ্থন কৰে।

## ব্যৱহাৰ আৰু ইণ্টাৰফেচ

```rust
//! দূৰৱৰ্তী লক্ষ্য বিশ্লেষণ, OpenSSH কনফিগাৰেচন নিয়ম পঢ়া, দূৰৱৰ্তী কমাণ্ড এছ্কেপ কৰা আৰু `SshTarget` আৰম্ভ কৰাৰ উদাহৰণ।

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

### দূৰৱৰ্তী লক্ষ্য বিশ্লেষণ

`parse_remote_spec`-এ `user@host:path`, `[ipv6]:path` আৰু `ssh://` ৰূপ বিশ্লেষণ কৰে। `SshTarget`-এ `~/.ssh/config` (`ProxyJump` আৰু `RequestTTY` সহ) আৰু কমাণ্ড-লাইন অধিৰোপিত পেৰামিটাৰ একত্ৰিত কৰি চূড়ান্ত সংযোগ লক্ষ্য নিৰ্মাণ কৰে।

### SSH ক্লায়েণ্ট আৰু নিৰ্বাহ চেনেল

`SshClient`-এ `hio` অসমকালীন TCP ফ্ল'ৰ ভিত্তিত সঞ্চাৰণ হেণ্ডশেক সম্পন্ন কৰে, কী ফাইল, `ssh-agent` বা পাসৱৰ্ড প্ৰমাণীকৰণক সমৰ্থন কৰে (`SshAuthConfig`-ৰ `Debug` আউটপুট সম্পূৰ্ণৰূপে সংবেদনশীল তথ্যবিহীন কৰা হয়; ছেছন ধ্বংস হওঁতে AEAD, `Poly1305` আৰু `PadRng` কী উপাদান শূন্য কৰা হয়)।

`SshExecChannel`-এ এটা সংযোগত দূৰৱৰ্তী নিৰ্বাহ চেনেল খোলে, বাইট-উইণ্ড' অনুসৰি মানক ফ্ল' দুয়োদিশে পঢ়ে-লিখে; পুনৰাবৃত্তিমূলক বহু-ধাপৰ `ProxyJump` (সৰ্বাধিক গভীৰতা 8) আৰু সঞ্চাৰিত বাইট বা সময় অনুসৰি ক্লায়েণ্ট-প্ৰেৰিত সক্ৰিয় KEX কী পৰিৱৰ্তনক সমৰ্থন কৰে; strict-KEX অৱস্থাত ক্ৰমসংখ্যা পুনৰাৰম্ভ হয় আৰু অপেক্ষাৰত কাৰ্যসমূহ সজাগ কৰা হয়। `test-util` বৈশিষ্ট্য সক্ৰিয় কৰিলে পুনৰ ব্যৱহাৰযোগ্য `MockSshServer` পৰীক্ষামূলক প্ৰতিস্থাপন ৰপ্তানি কৰিব পাৰি।

### নিয়ন্ত্ৰণ চেনেল

- `SshControlChannel`: প্ৰমাণীকৃত `SshExecChannel`-ৰ ওপৰত `ControlChannel` স্থাপন কৰে, `MPCTL1\n` প্ৰাৰম্ভিক ফ্ৰেম পঢ়ে আৰু দৈৰ্ঘ্য-প্ৰিফিক্সযুক্ত [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) নিয়ন্ত্ৰণ বাৰ্তা প্ৰেৰণ-গ্ৰহণ কৰে; দূৰৱৰ্তী মেছিনত নিৰ্বাহযোগ্য ফাইল নাথাকিলে (বাহিৰ হোৱা ক'ড 127) ই ইনষ্টলেচন সূচনা ত্ৰুটি ঘূৰাই দিয়ে।
- `StdioControlChannel`: ছাৰ্ভাৰ-পক্ষৰ বাস্তৱায়ন; ই মানক ইনপুট-আউটপুট পাইপৰ ভিত্তিত 4-বাইট বৃহৎ-অৱস্থানীয় দৈৰ্ঘ্য-প্ৰিফিক্সযুক্ত [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) নিয়ন্ত্ৰণ বাৰ্তা প্ৰেৰণ-গ্ৰহণ কৰে।

### হোষ্ট কী নীতি

`HostKeyPolicy`-এ `~/.ssh/known_hosts`-ৰ স্বাক্ষৰ পৰীক্ষাৰ আচৰণ নিয়ন্ত্ৰণ কৰে: `Strict` কঠোৰভাৱে মিল কৰে, `AcceptNew` প্ৰথমবাৰ বিশ্বাস কৰি ফাইলত লিখে, আৰু `Insecure` পৰীক্ষা উপেক্ষা কৰে।
