# దూర నియంత్రణ ప్రసారం

`mpath-ssh` `hio` అసింక్రనస్ రన్‌టైమ్‌పై SSHv2 ప్రోటోకాల్ స్టాక్‌ను నేరుగా అమలు చేస్తుంది; బాహ్య `ssh` సబ్‌ప్రాసెస్ లేదా `tokio`పై ఆధారపడదు. ఇది దూరస్థ వైపు సర్వర్‌ను ప్రారంభించి, ప్రామాణిక ఇన్‌పుట్-అవుట్‌పుట్ ద్వారా [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) నియంత్రణ సిగ్నల్‌లను పంపించగలదు.

`curve25519-sha256` కీ ఎక్స్‌చేంజ్, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` మరియు `aes128-gcm@openssh.com` ఆథెంటికేటెడ్ ఎన్‌క్రిప్షన్‌లను మద్దతు ఇస్తుంది; OpenSSH కాన్ఫిగరేషన్, `known_hosts` హోస్ట్ ధృవీకరణ, అలాగే `ssh-agent`, కీ ఫైల్‌లు మరియు పాస్‌వర్డ్ ఆథెంటికేషన్‌లను కూడా మద్దతు ఇస్తుంది.

## ఉపయోగం మరియు ఇంటర్‌ఫేస్

```rust
//! దూరస్థ లక్ష్యాన్ని విశ్లేషించడం, OpenSSH కాన్ఫిగరేషన్ నియమాలను చదవడం, దూరస్థ కమాండ్‌లను ఎస్కేప్ చేయడం మరియు `SshTarget`ను ప్రారంభించడాన్ని ప్రదర్శిస్తుంది.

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

### దూరస్థ లక్ష్య విశ్లేషణ

`parse_remote_spec` `user@host:path`, `[ipv6]:path` మరియు `ssh://` రూపాలను విశ్లేషిస్తుంది. `SshTarget` `~/.ssh/config` (`ProxyJump` మరియు `RequestTTY`తో సహా) మరియు కమాండ్-లైన్ ఓవర్‌రైడ్ పారామీటర్లను కలిపి, అంతిమ కనెక్షన్ లక్ష్యాన్ని రూపొందిస్తుంది.

### SSH క్లయింట్ మరియు ఎగ్జిక్యూషన్ ఛానెల్

`SshClient` `hio` అసింక్రనస్ TCP స్ట్రీమ్ ఆధారంగా ట్రాన్స్‌ఫర్ హ్యాండ్‌షేక్‌ను పూర్తి చేస్తుంది; కీ ఫైల్, `ssh-agent` లేదా పాస్‌వర్డ్ ఆథెంటికేషన్‌లను మద్దతు ఇస్తుంది (`SshAuthConfig` యొక్క `Debug` అవుట్‌పుట్ పూర్తిగా సున్నితమైన డేటాను మరుగుదల చేస్తుంది; సెషన్ నాశనం చేసినప్పుడు AEAD, `Poly1305` మరియు `PadRng` కీ మెటీరియల్‌లను శూన్యం చేస్తుంది).

`SshExecChannel` ఒకే కనెక్షన్‌పై దూరస్థ ఎగ్జిక్యూషన్ ఛానెల్‌ను తెరిచి, బైట్ విండో ప్రకారం ప్రామాణిక స్ట్రీమ్‌లను ద్విదిక్తికంగా చదువుతుంది మరియు రాస్తుంది; పునరావృత మల్టీ-హాప్ `ProxyJump` (గరిష్ఠ లోతు 8) మరియు ట్రాన్స్‌ఫర్ చేసిన బైట్‌లు లేదా సమయాన్ని బట్టి క్లయింట్-ప్రేరిత KEX కీ రోటేషన్‌ను మద్దతు ఇస్తుంది. strict-KEX పరిస్థితిలో సీక్వెన్స్ నంబర్‌ను రీసెట్ చేసి, ఎదురుచూస్తున్న

### నియంత్రణ ఛానల్

- `SshControlChannel`: ధ్రువీకరించబడిన `SshExecChannel` పై `ControlChannel` ను స్థాపించి, `MPCTL1\n` ప్రీఫిక్స్ ఫ్రేమ్‌ను చదివి, పొడవు ప్రీఫిక్స్‌తో కూడిన [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) నియంత్రణ సందేశాలను పంపి-పొందుతుంది; రిమోట్‌లో నిర్వహణీయ ఫైల్ లేకపోతే (ఎగ్జిట్ కోడ్ 127), ఇన్‌స్టాలేషన్ సూచన తప్పును తిరిగి ఇస్తుంది.
- `StdioControlChannel`: సర్వర్ అమలు; ప్రామాణిక ఇన్‌పుట్-అవుట్‌పుట్ పైప్‌ల ఆధారంగా 4-బైట్ బిగ్-ఎండియన్ పొడవు ప్రీఫిక్స్‌తో కూడిన [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) నియంత్రణ సందేశాలను పంపి-పొందుతుంది.

### హోస్ట్ కీ విధానం

`HostKeyPolicy` `~/.ssh/known_hosts` యొక్క సంతకం ధ్రువీకరణ ప్రవర్తనను నియంత్రిస్తుంది: `Strict` కఠినంగా సరిపోలుతుంది, `AcceptNew` మొదటిసారి నమ్మకంతో నమోదు చేస్తుంది, `Insecure` ధ్రువీకరణను విడిచిపెడుతుంది.
