# ਦੂਰਸਥ ਨਿਯੰਤਰਣ ਸਤਹ ਟ੍ਰਾਂਸਮਿਸ਼ਨ

`mpath-ssh` `hio` ਦੇ ਅਸਿੰਕ੍ਰੋਨਸ ਰਨਟਾਈਮ ਉੱਤੇ ਸਿੱਧਾ SSHv2 ਪ੍ਰੋਟੋਕੋਲ ਸਟੈਕ ਲਾਗੂ ਕਰਦਾ ਹੈ, ਬਿਨਾਂ ਬਾਹਰੀ `ssh` ਸਬਪ੍ਰੋਸੈਸ ਜਾਂ `tokio` ਦੇ। ਇਹ ਦੂਰਸਥ ਪਾਸੇ ਸਰਵਰ ਚਾਲੂ ਕਰ ਸਕਦਾ ਹੈ ਅਤੇ ਮਿਆਰੀ ਇਨਪੁੱਟ/ਆਉਟਪੁੱਟ ਰਾਹੀਂ [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) ਨਿਯੰਤਰਣ ਸਿਗਨਲ ਭੇਜਦਾ ਹੈ।

`curve25519-sha256` ਕੁੰਜੀ ਅਦਲ-ਬਦਲ, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` ਅਤੇ `aes128-gcm@openssh.com` ਪ੍ਰਮਾਣਿਤ ਐਨਕ੍ਰਿਪਸ਼ਨ, OpenSSH ਕੌਂਫਿਗਰੇਸ਼ਨ ਅਤੇ `known_hosts` ਹੋਸਟ ਪ੍ਰਮਾਣਿਕਤਾ, ਅਤੇ `ssh-agent`, ਕੁੰਜੀ ਫ਼ਾਈਲਾਂ ਅਤੇ ਪਾਸਵਰਡ ਪ੍ਰਮਾਣਿਕਤਾ ਦਾ ਸਮਰਥਨ ਕਰਦਾ ਹੈ।

## ਵਰਤੋਂ ਅਤੇ ਇੰਟਰਫ਼ੇਸ

```rust
//! ਦੂਰਸਥ ਟਾਰਗੇਟ ਦਾ ਵਿਸ਼ਲੇਸ਼ਣ, OpenSSH ਕੌਂਫਿਗਰੇਸ਼ਨ ਨਿਯਮਾਂ ਦੀ ਪੜ੍ਹਤ, ਦੂਰਸਥ ਕਮਾਂਡਾਂ ਨੂੰ ਐਸਕੇਪ ਕਰਨਾ ਅਤੇ `SshTarget` ਨੂੰ initialize ਕਰਨ ਦਾ ਡੈਮੋ।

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

### ਦੂਰਸਥ ਟਾਰਗੇਟ ਵਿਸ਼ਲੇਸ਼ਣ

`parse_remote_spec` `user@host:path`, `[ipv6]:path` ਅਤੇ `ssh://` ਰੂਪਾਂ ਦਾ ਵਿਸ਼ਲੇਸ਼ਣ ਕਰਦਾ ਹੈ। `SshTarget` `~/.ssh/config` (ਜਿਸ ਵਿੱਚ `ProxyJump` ਅਤੇ `RequestTTY` ਸ਼ਾਮਲ ਹਨ) ਅਤੇ ਕਮਾਂਡ-ਲਾਈਨ ਓਵਰਰਾਈਡ ਪੈਰਾਮੀਟਰਾਂ ਨੂੰ ਮਿਲਾ ਕੇ ਅੰਤਿਮ ਕਨੈਕਸ਼ਨ ਟਾਰਗੇਟ ਬਣਾਉਂਦਾ ਹੈ।

### SSH ਕਲਾਇੰਟ ਅਤੇ ਐਗਜ਼ੀਕਿਊਸ਼ਨ ਚੈਨਲ

`SshClient` `hio` ਦੀਆਂ ਅਸਿੰਕ੍ਰੋਨਸ TCP ਸਟ੍ਰੀਮਾਂ ਉੱਤੇ ਟ੍ਰਾਂਸਪੋਰਟ ਹੈਂਡਸ਼ੇਕ ਪੂਰਾ ਕਰਦਾ ਹੈ ਅਤੇ ਕੁੰਜੀ ਫ਼ਾਈਲਾਂ, `ssh-agent` ਜਾਂ ਪਾਸਵਰਡ ਪ੍ਰਮਾਣਿਕਤਾ ਦਾ ਸਮਰਥਨ ਕਰਦਾ ਹੈ (`SshAuthConfig` ਦਾ `Debug` ਆਉਟਪੁੱਟ ਪੂਰੀ ਤਰ੍ਹਾਂ ਰੀਡੈਕਟ ਕੀਤਾ ਜਾਂਦਾ ਹੈ, ਸੈਸ਼ਨ ਨਸ਼ਟ ਹੋਣ ਵੇਲੇ AEAD, `Poly1305` ਅਤੇ `PadRng` ਕੁੰਜੀ ਸਮੱਗਰੀ ਜ਼ੀਰੋ ਕੀਤੀ ਜਾਂਦੀ ਹੈ)।

`SshExecChannel` ਇੱਕ ਹੀ ਕਨੈਕਸ਼ਨ ਉੱਤੇ ਦੂਰਸਥ ਐਗਜ਼ੀਕਿਊਸ਼ਨ ਚੈਨਲ ਖੋਲ੍ਹਦਾ ਹੈ ਅਤੇ ਬਾਈਟ ਵਿੰਡੋ ਦੇ ਆਧਾਰ ਉੱਤੇ ਮਿਆਰੀ ਸਟ੍ਰੀਮਾਂ ਨੂੰ ਦੋ-ਪਾਸੀ ਪੜ੍ਹਦਾ/ਲਿਖਦਾ ਹੈ; ਇਹ ਪੁਨਰਾਵਰਤੀ ਮਲਟੀ-ਹੌਪ `ProxyJump` (ਡੂੰਘਾਈ ਦੀ ਸੀਮਾ 8) ਅਤੇ ਟ੍ਰਾਂਸਫ਼ਰ ਹੋਏ ਬਾਈਟਾਂ ਜਾਂ ਸਮੇਂ ਦੇ ਆਧਾਰ ਉੱਤੇ ਕਲਾਇੰਟ ਵੱਲੋਂ ਸ਼ੁਰੂ ਕੀਤੀ ਜਾਣ ਵਾਲੀ KEX ਕੁੰਜੀ ਰੋਟੇਸ਼ਨ ਦਾ ਸਮਰਥਨ ਕਰਦਾ ਹੈ; strict-KEX ਅਧੀਨ ਸੀਕੁਐਂਸ ਨੰਬਰ ਰੀਸੈੱਟ ਹੁੰਦੇ ਹਨ ਅਤੇ ਉਡੀਕ ਰਹੇ ਟਾਸਕ ਜਗਾਏ ਜਾਂਦੇ ਹਨ। `test-util` ਫੀਚਰ ਚਾਲੂ ਕਰਨ ਨਾਲ ਦੁਬਾਰਾ ਵਰਤੋਂ ਯੋਗ `MockSshServer` ਟੈਸਟ ਡਬਲ ਐਕਸਪੋਰਟ ਕੀਤਾ ਜਾ ਸਕਦਾ ਹੈ।

### ਨਿਯੰਤਰਣ ਚੈਨਲ

- `SshControlChannel`: ਪ੍ਰਮਾਣਿਤ `SshExecChannel` ਉੱਤੇ `ControlChannel` ਸਥਾਪਤ ਕਰਦਾ ਹੈ, `MPCTL1\n` ਪ੍ਰੀਫ਼ਿਕਸ ਫ਼ਰੇਮ ਪੜ੍ਹਦਾ ਹੈ, ਅਤੇ ਲੰਬਾਈ-ਪ੍ਰੀਫ਼ਿਕਸ ਵਾਲੇ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ਨਿਯੰਤਰਣ ਸੰਦੇਸ਼ ਭੇਜਦਾ/ਪ੍ਰਾਪਤ ਕਰਦਾ ਹੈ; ਜਦੋਂ ਦੂਰਸਥ ਪਾਸੇ ਐਗਜ਼ੀਕਿਊਟੇਬਲ ਫ਼ਾਈਲ ਨਹੀਂ ਹੁੰਦੀ (ਐਗਜ਼ਿਟ ਕੋਡ 127), ਤਾਂ ਇੰਸਟਾਲ ਕਰਨ ਦੀ ਸਲਾਹ ਵਾਲੀ ਗਲਤੀ ਵਾਪਸ ਕਰਦਾ ਹੈ।
- `StdioControlChannel`: ਸਰਵਰ-ਸਾਈਡ ਲਾਗੂਕਰਨ, ਜੋ ਮਿਆਰੀ ਇਨਪੁੱਟ/ਆਉਟਪੁੱਟ ਪਾਈਪਾਂ ਦੇ ਆਧਾਰ ਉੱਤੇ 4-ਬਾਈਟ ਬਿਗ-ਐਂਡੀਅਨ ਲੰਬਾਈ ਪ੍ਰੀਫ਼ਿਕਸ ਵਾਲੇ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ਨਿਯੰਤਰਣ ਸੰਦੇਸ਼ ਭੇਜਦਾ/ਪ੍ਰਾਪਤ ਕਰਦਾ ਹੈ।

### ਹੋਸਟ ਕੁੰਜੀ ਨੀਤੀ

`HostKeyPolicy` `~/.ssh/known_hosts` ਦੀ ਸਿਗਨੇਚਰ ਜਾਂਚ ਦੇ ਵਿਵਹਾਰ ਨੂੰ ਨਿਯੰਤਰਿਤ ਕਰਦਾ ਹੈ: `Strict` ਸਖ਼ਤ ਮੇਲ ਕਰਦਾ ਹੈ, `AcceptNew` ਪਹਿਲੀ ਵਾਰ ਭਰੋਸਾ ਕਰਕੇ ਦਰਜ ਕਰਦਾ ਹੈ, ਅਤੇ `Insecure` ਜਾਂਚ ਛੱਡ ਦਿੰਦਾ ਹੈ।
