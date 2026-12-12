# রিমোট কন্ট্রোল প্লেন স্থানান্তর

`mpath-ssh` `hio` অ্যাসিঙ্ক্রোনাস রানটাইমে সরাসরি SSHv2 প্রোটোকল স্ট্যাক বাস্তবায়ন করে, বাহ্যিক `ssh` সাবপ্রসেস বা `tokio`-এর ওপর নির্ভর করে না। এটি রিমোটে সার্ভার শুরু করতে পারে এবং স্ট্যান্ডার্ড ইনপুট-আউটপুটের মাধ্যমে [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) নিয়ন্ত্রণ সংকেত পাঠাতে পারে।

`curve25519-sha256` কী বিনিময়, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` এবং `aes128-gcm@openssh.com` অথেন্টিকেটেড এনক্রিপশন, OpenSSH কনফিগারেশন ও `known_hosts` হোস্ট যাচাই, এবং `ssh-agent`, কী ফাইল ও পাসওয়ার্ড অথেন্টিকেশন সমর্থন করে।

## ব্যবহার ও ইন্টারফেস

```rust
//! রিমোট লক্ষ্য বিশ্লেষণ, OpenSSH কনফিগারেশন নিয়ম পড়া, রিমোট কমান্ড এস্কেপ করা এবং `SshTarget` ইনিশিয়ালাইজ করার প্রদর্শন।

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

### রিমোট লক্ষ্য বিশ্লেষণ

`parse_remote_spec` `user@host:path`, `[ipv6]:path` ও `ssh://` ফরম্যাট বিশ্লেষণ করে। `SshTarget` `~/.ssh/config` (যেখানে `ProxyJump` ও `RequestTTY` রয়েছে) এবং কমান্ড-লাইন ওভাররাইড প্যারামিটার একত্রে ব্যবহার করে চূড়ান্ত সংযোগ লক্ষ্য তৈরি করে।

### SSH ক্লায়েন্ট ও নির্বাহ চ্যানেল

`SshClient` `hio` অ্যাসিঙ্ক্রোনাস TCP স্ট্রিমে স্থানান্তর হ্যান্ডশেক সম্পন্ন করে এবং কী ফাইল, `ssh-agent` বা পাসওয়ার্ড অথেন্টিকেশন সমর্থন করে (`SshAuthConfig`-এর `Debug` আউটপুট সম্পূর্ণভাবে ডেসেনসিটাইজ করা হয়; সেশন ধ্বংসের সময় AEAD, `Poly1305` ও `PadRng` কী উপাদান শূন্য করে দেওয়া হয়)।

`SshExecChannel` একটি সংযোগে রিমোট নির্বাহ চ্যানেল খোলে এবং বাইট-উইন্ডোর ভিত্তিতে স্ট্যান্ডার্ড স্ট্রিমে দ্বিমুখী পড়া-লেখা করে; ইটারেটিভ মাল্টি-হপ `ProxyJump` (সর্বোচ্চ গভীরতা 8) এবং স্থানান্তরিত বাইট বা সময়ের ভিত্তিতে ক্লায়েন্ট-উদ্যোগী KEX কী পরিবর্তন সমর্থন করে; strict-KEX-এ সিকোয়েন্স নম্বর রিসেট হয় এবং অপেক্ষমান টাস্কগুলো সক্রিয় হয়। `test-util` ফিচার সক্রিয় করলে পুনর্ব্যবহারযোগ্য `MockSshServer` টেস্ট স্টাব রপ্তানি করা যায়।

### নিয়ন্ত্রণ চ্যানেল

- `SshControlChannel`: অথেন্টিকেটেড `SshExecChannel`-এর ওপর `ControlChannel` স্থাপন করে, `MPCTL1\n` প্রিফিক্স ফ্রেম পড়ে এবং দৈর্ঘ্য-প্রিফিক্সসহ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) নিয়ন্ত্রণ বার্তা পাঠায় ও গ্রহণ করে; রিমোটে এক্সিকিউটেবল ফাইল না থাকলে (এক্সিট কোড 127) ইনস্টলেশন নির্দেশসহ ত্রুটি ফেরত পাঠায়।
- `StdioControlChannel`: সার্ভার-সাইড বাস্তবায়ন; স্ট্যান্ডার্ড ইনপুট-আউটপুট পাইপের ভিত্তিতে 4-বাইট বিগ-এন্ডিয়ান দৈর্ঘ্য-প্রিফিক্সসহ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) নিয়ন্ত্রণ বার্তা পাঠায় ও গ্রহণ করে।

### হোস্ট কী নীতি

`HostKeyPolicy` `~/.ssh/known_hosts`-এর সাইন-যাচাই আচরণ নিয়ন্ত্রণ করে: `Strict` কঠোরভাবে মিল নিশ্চিত করে, `AcceptNew` প্রথমবার বিশ্বাসযোগ্য হিসেবে গ্রহণ করে এবং লিখে দেয়, `Insecure` যাচাই এড়িয়ে যায়।
