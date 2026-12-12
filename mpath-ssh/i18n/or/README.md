# ଦୂର ନିୟନ୍ତ୍ରଣ ଇଣ୍ଟରଫେସ୍ ଟ୍ରାନ୍ସମିସନ୍

`mpath-ssh` `hio` ଆସିଙ୍କ୍ରୋନସ୍ ରନ୍‌ଟାଇମ୍ ଉପରେ ସିଧାସଳଖ SSHv2 ପ୍ରୋଟୋକଲ୍ ଷ୍ଟାକ୍ କାର୍ଯ୍ୟାନ୍ୱୟନ କରେ, ବାହ୍ୟ `ssh` ସବ୍‌ପ୍ରୋସେସ୍ କିମ୍ବା `tokio` ଉପରେ ନିର୍ଭର କରେ ନାହିଁ। ଏହା ଦୂରସ୍ଥ ସର୍ଭର୍‌କୁ ଆରମ୍ଭ କରିପାରେ ଏବଂ ମାନକ ଇନ୍‌ପୁଟ୍ ଓ ଆଉଟ୍‌ପୁଟ୍ ମାଧ୍ୟମରେ [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) ନିୟନ୍ତ୍ରଣ ସିଗ୍ନାଲ୍ ପଠାଇପାରେ।

`curve25519-sha256` କୀ ଏକ୍ସଚେଞ୍ଜ, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` ଓ `aes128-gcm@openssh.com` ପ୍ରମାଣୀକୃତ ଏନ୍‌କ୍ରିପ୍ସନ୍, OpenSSH କନଫିଗରେସନ୍ ଓ `known_hosts` ହୋଷ୍ଟ ଯାଞ୍ଚ, ଏବଂ `ssh-agent`, କୀ ଫାଇଲ୍ ଓ ପାସୱାର୍ଡ ପ୍ରମାଣୀକରଣକୁ ସମର୍ଥନ କରେ।

## ବ୍ୟବହାର ଓ ଇଣ୍ଟରଫେସ୍

```rust
//! ଦୂରସ୍ଥ ଲକ୍ଷ୍ୟ ବିଶ୍ଳେଷଣ, OpenSSH କନଫିଗରେସନ୍ ନିୟମ ପଢ଼ିବା, ଦୂରସ୍ଥ କମାଣ୍ଡ ଏସ୍କେପ୍ କରିବା ଏବଂ `SshTarget` ଆରମ୍ଭ କରିବାର ଉଦାହରଣ।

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

### ଦୂରସ୍ଥ ଲକ୍ଷ୍ୟ ବିଶ୍ଳେଷଣ

`parse_remote_spec` `user@host:path`, `[ipv6]:path` ଓ `ssh://` ରୂପଗୁଡ଼ିକୁ ବିଶ୍ଳେଷଣ କରେ। `SshTarget` `~/.ssh/config` (ଯାହାରେ `ProxyJump` ଓ `RequestTTY` ଅଛି) ଏବଂ କମାଣ୍ଡ-ଲାଇନ୍ ଓଭରରାଇଡ୍ ପାରାମିଟର୍‌କୁ ମିଶାଇ ଚୂଡ଼ାନ୍ତ ସଂଯୋଗ ଲକ୍ଷ୍ୟ ସୃଷ୍ଟି କରେ।

### SSH କ୍ଲାଏଣ୍ଟ ଓ ନିର୍ବାହ ଚ୍ୟାନେଲ୍

`SshClient` `hio` ଆଧାରିତ ଆସିଙ୍କ୍ରୋନସ୍ TCP ଷ୍ଟ୍ରିମ୍‌ରେ ଟ୍ରାନ୍ସମିସନ୍ ହ୍ୟାଣ୍ଡଶେକ୍ ସମ୍ପନ୍ନ କରେ, କୀ ଫାଇଲ୍, `ssh-agent` କିମ୍ବା ପାସୱାର୍ଡ ପ୍ରମାଣୀକରଣକୁ ସମର୍ଥନ କରେ (`SshAuthConfig`ର `Debug` ଆଉଟପୁଟ୍ ସମ୍ପୂର୍ଣ୍ଣ ଭାବେ ଡିସେନ୍ସିଟାଇଜ୍ ହୁଏ, ସେସନ୍ ବିନାଶ ସମୟରେ AEAD, `Poly1305` ଏବଂ `PadRng` କୀ ମାଟେରିଆଲ୍ ଶୂନ୍ୟ କରାଯାଏ)।

`SshExecChannel` ଏକକ କନେକ୍ସନ୍‌ରେ ରିମୋଟ୍ ଏକ୍ଜିକ୍ୟୁସନ୍ ଚ୍ୟାନେଲ୍ ଖୋଲେ, ବାଇଟ୍-ଆଧାରିତ ୱିଣ୍ଡୋ ମାଧ୍ୟମରେ ଷ୍ଟାଣ୍ଡାର୍ଡ ଷ୍ଟ୍ରିମ୍‌କୁ ଦ୍ୱିମୁଖୀ ଭାବେ ପଢ଼େ ଓ ଲେଖେ; ଇଟରେଟିଭ୍ ମଲ୍ଟି-ହପ୍ `ProxyJump` (ଗଭୀରତାର ସର୍ବାଧିକ ସୀମା 8) ଏବଂ ଟ୍ରାନ୍ସମିଟ୍ ହୋଇଥିବା ବାଇଟ୍ କିମ୍ବା ସମୟ ଆଧାରରେ କ୍ଲାଏଣ୍ଟ୍-ଆକ୍ଟିଭେଟେଡ୍ KEX କୀ ରୋଲ୍‌ଓଭର୍‌କୁ ସମର୍ଥନ କରେ, strict-KEX ଅଧୀନରେ ସିକ୍ୱେନ୍ସ ନମ୍ବର ପୁନଃସେଟ୍ ହୁଏ ଏବଂ ଅପେକ୍ଷାରତ କାର୍ଯ୍ୟଗୁଡ଼ିକୁ ସକ୍ରିୟ କରାଯାଏ। `test-util` ଫିଚର୍ ସକ୍ରିୟ କଲେ ପୁନଃବ୍ୟବହାରଯୋଗ୍ୟ `MockSshServer` ଟେଷ୍ଟ ଡମିକୁ ଏକ୍ସପୋର୍ଟ କରାଯାଇପାରେ।

### ନିୟନ୍ତ୍ରଣ ଚ୍ୟାନେଲ୍

- `SshControlChannel`: ପ୍ରମାଣୀକୃତ `SshExecChannel` ଉପରେ `ControlChannel` ସ୍ଥାପନ କରେ, `MPCTL1\n` ପ୍ରିଫିକ୍ସ ଫ୍ରେମ୍ ପଢ଼େ ଏବଂ ଦୈର୍ଘ୍ୟ-ପ୍ରିଫିକ୍ସଯୁକ୍ତ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ନିୟନ୍ତ୍ରଣ ସନ୍ଦେଶ ପଠାଏ ଓ ଗ୍ରହଣ କରେ; ରିମୋଟ୍‌ରେ ଏକ୍ଜିକ୍ୟୁଟେବଲ୍ ଫାଇଲ୍ ଅନୁପସ୍ଥିତ ହେଲେ (ଏକ୍ଜିଟ୍ କୋଡ୍ 127) ଇନ୍‌ଷ୍ଟଲେସନ୍ ସୂଚନା ସହିତ ତ୍ରୁଟି ଫେରାଯାଏ।
- `StdioControlChannel`: ସର୍ଭର୍-ସାଇଡ୍ କାର୍ଯ୍ୟାନ୍ୱୟନ, ଷ୍ଟାଣ୍ଡାର୍ଡ ଇନ୍‌ପୁଟ୍ ଓ ଆଉଟପୁଟ୍ ପାଇପ୍ ଆଧାରରେ 4-ବାଇଟ୍ ବିଗ୍-ଏଣ୍ଡିଆନ୍ ଦୈର୍ଘ୍ୟ ପ୍ରିଫିକ୍ସଯୁକ୍ତ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ନିୟନ୍ତ୍ରଣ ସନ୍ଦେଶ ପଠାଏ ଓ ଗ୍ରହଣ କରେ।

### ହୋଷ୍ଟ କୀ ନୀତି

`HostKeyPolicy` `~/.ssh/known_hosts`ର ସିଗ୍ନେଚର୍ ଯାଞ୍ଚ ଆଚରଣକୁ ନିୟନ୍ତ୍ରଣ କରେ: `Strict` କଠୋର ମେଳ, `AcceptNew` ପ୍ରଥମ ଥର ବିଶ୍ୱାସ କରି ଲେଖେ, ଏବଂ `Insecure` ଯାଞ୍ଚକୁ ଛାଡ଼ିଦିଏ।
