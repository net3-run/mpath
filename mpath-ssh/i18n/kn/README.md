# ದೂರ ನಿಯಂತ್ರಣ ಮುಖವರ್ತನೆ ವರ್ಗಾವಣೆ

`mpath-ssh` ಅನ್ನು `hio` ಅಸಿಂಕ್ರೋನಸ್ ರನ್‌ಟೈಮ್‌ನ ಮೇಲೆ ನೇರವಾಗಿ SSHv2 ಪ್ರೋಟೋಕಾಲ್ ಸ್ಟ್ಯಾಕ್ ಅನ್ನು ಅನುಷ್ಠಾನಗೊಳಿಸಲಾಗಿದೆ; ಹೊರಗಿನ `ssh` ಉಪಪ್ರಕ್ರಿಯೆ ಅಥವಾ `tokio` ಅನ್ನು ಅವಲಂಬಿಸುವುದಿಲ್ಲ. ಇದು ದೂರಸ್ಥ ಸರ್ವರ್‌ವನ್ನು ಪ್ರಾರಂಭಿಸಬಹುದು ಮತ್ತು ಪ್ರಮಾಣಿತ ಇನ್‌ಪುಟ್-ಔಟ್‌ಪುಟ್ ಮೂಲಕ [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) ನಿಯಂತ್ರಣ ಸಂಕೇತಗಳನ್ನು ವರ್ಗಾಯಿಸಬಹುದು.

`curve25519-sha256` ಕೀ ವಿನಿಮಯ, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` ಮತ್ತು `aes128-gcm@openssh.com` ಪ್ರಮಾಣೀಕೃತ ಶ್ರೇಯಣಿ, OpenSSH ಕಾನ್ಫಿಗರೇಶನ್ ಮತ್ತು `known_hosts` ಹೋಸ್ಟ್ ಪರಿಶೀಲನೆ, ಹಾಗೆಯೇ `ssh-agent`, ಕೀ ಫೈಲ್ ಮತ್ತು ಪಾಸ್‌ವರ್ಡ್ ಪ್ರಮಾಣೀಕರಣವನ್ನು ಬೆಂಬಲಿಸುತ್ತದೆ.

## ಬಳಕೆ ಮತ್ತು ಇಂಟರ್‌ಫೇಸ್

```rust
//! ದೂರಸ್ಥ ಗುರಿಯನ್ನು ವಿಶ್ಲೇಷಿಸುವುದು, OpenSSH ಕಾನ್ಫಿಗರೇಶನ್ ನಿಯಮಗಳನ್ನು ಓದುವುದು, ದೂರಸ್ಥ ಆದೇಶಗಳನ್ನು ಎಸ್ಕೇಪ್ ಮಾಡುವುದು ಮತ್ತು `SshTarget` ಅನ್ನು ಆರಂಭಿಸುವುದನ್ನು ಪ್ರದರ್ಶಿಸುತ್ತದೆ.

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

### ದೂರಸ್ಥ ಗುರಿ ವಿಶ್ಲೇಷಣೆ

`parse_remote_spec` ಅನ್ನು `user@host:path`, `[ipv6]:path` ಮತ್ತು `ssh://` ರೂಪಗಳನ್ನು ವಿಶ್ಲೇಷಿಸುತ್ತದೆ. `SshTarget` ಅನ್ನು `~/.ssh/config` (`ProxyJump` ಮತ್ತು `RequestTTY` ಸೇರಿದಂತೆ) ಮತ್ತು ಕಮಾಂಡ್-ಲೈನ್ ಓವರ್‌ರೈಟ್ ಪ್ಯಾರಾಮೀಟರ್‌ಗಳೊಂದಿಗೆ ಸಂಯೋಜಿಸಿ ಅಂತಿಮ ಸಂಪರ್ಕ ಗುರಿಯನ್ನು ರೂಪಿಸುತ್ತದೆ.

### SSH ಕ್ಲೈಂಟ್ ಮತ್ತು ನಿರ್ವಹಣಾ ಚಾನೆಲ್

`SshClient` ಅನ್ನು `hio` ಅಸಿಂಕ್ರೋನಸ್ TCP ಸ್ಟ್ರೀಮ್ ಆಧರಿಸಿ ವರ್ಗಾವಣೆ ಹ್ಯಾಂಡ್‌ಶೇಕ್ ಅನ್ನು ಪೂರ್ಣಗೊಳಿಸಲಾಗಿದೆ; ಕೀ ಫೈಲ್, `ssh-agent` ಅಥವಾ ಪಾಸ್‌ವರ್ಡ್ ಪ್ರಮಾಣೀಕರಣವನ್ನು ಬೆಂಬಲಿಸುತ್ತದೆ (`SshAuthConfig` ನ `Debug` ಔಟ್‌ಪುಟ್ ಸಂಪೂರ್ಣವಾಗಿ ಸಂವೇದನಾಶೀಲ ಮಾಹಿತಿಯನ್ನು ಮರೆಮಾಚುತ್ತದೆ; ಸೆಷನ್ ನಾಶವಾದಾಗ AEAD, `Poly1305` ಮತ್ತು `PadRng` ಕೀ ಸಾಮಗ್ರಿಗಳನ್ನು ಶೂನ್ಯಗೊಳಿಸಲಾಗುತ್ತದೆ).

`SshExecChannel` ಒಂದೇ ಸಂಪರ್ಕದಲ್ಲಿ ದೂರಸ್ಥ ನಿರ್ವಹಣಾ ಚಾನೆಲ್‌ನನ್ನು ತೆರೆಯುತ್ತದೆ; ಬೈಟ್ ವಿಂಡೋ ಆಧಾರದಲ್ಲಿ ಪ್ರಮಾಣಿತ ಸ್ಟ್ರೀಮ್‌ಗಳನ್ನು ದ್ವಿಮುಖವಾಗಿ ಓದಿ ಬರೆಯುತ್ತದೆ; ಪುನರಾವರ್ತಿತ ಬಹು-ಹಾಪ್ `ProxyJump` (ಗರಿಷ್ಠ ಆಳ 8) ಮತ್ತು ವರ್ಗಾಯಿಸಿದ ಬೈಟ್‌ಗಳು ಅಥವಾ ಅವಧಿಯ ಆಧಾರದಲ್ಲಿ ಕ್ಲೈಂಟ್-ಪ್ರೇರಿತ KEX ಕೀ ಪರಿವರ್ತನೆಯನ್ನು ಬೆಂಬಲಿಸುತ್ತದೆ. strict-KEX ಸ್ಥಿತಿಯಲ್ಲಿ ಸರಣಿ ಸಂಖ್ಯೆಯನ್ನು ರೀಸೆಟ್ ಮಾಡಿ ಕಾಯುತ್ತಿರುವ ಕಾರ್ಯಗಳನ್ನು ಎಚ್ಚರಿಸಲಾಗುತ್ತದೆ. `test-util` ಫೀಚರ್ ಸಕ್ರಿಯಗೊಳಿಸಿದರೆ, ಮರುಬಳಕೆಗೆ ಸೂಕ್ತವಾದ `MockSshServer` ಪರೀಕ್ಷಾ ಪ್ರತಿನಿಧಿಯನ್ನು ರಫ್ತು ಮಾಡಬಹುದು.

### ನಿಯಂತ್ರಣ ಚಾನೆಲ್

- `SshControlChannel`: ಪ್ರಮಾಣೀಕರಿಸಲಾದ `SshExecChannel` ಮೇಲೆ `ControlChannel` ಅನ್ನು ಸ್ಥಾಪಿಸಿ, `MPCTL1\n` ಪ್ರಾರಂಭಿಕ ಫ್ರೇಮ್‌ನನ್ನು ಓದಿ, ಉದ್ದದ ಪೂರ್ವಸೂಚಕವಿರುವ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ನಿಯಂತ್ರಣ ಸಂದೇಶಗಳನ್ನು ಕಳುಹಿಸಿ ಸ್ವೀಕರಿಸುತ್ತದೆ; ದೂರಸ್ಥವಾಗಿ ನಿರ್ವಹಿಸಬಹುದಾದ ಫೈಲ್ ಇಲ್ಲದಿದ್ದರೆ (ನಿರ್ಗಮನ ಕೋಡ್ 127), ಸ್ಥಾಪನೆ ಸೂಚನಾ ದೋಷವನ್ನು ಹಿಂತಿರುಗಿಸುತ್ತದೆ.
- `StdioControlChannel`: ಸರ್ವರ್ ಅನುಷ್ಠಾನ; ಪ್ರಮಾಣಿತ ಇನ್‌ಪುಟ್-ಔಟ್‌ಪುಟ್ ಪೈಪ್‌ಗಳನ್ನು ಆಧರಿಸಿ 4-ಬೈಟ್ ಬಿಗ್-ಎಂಡಿಯನ್ ಉದ್ದದ ಪೂರ್ವಸೂಚಕವಿರುವ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ನಿಯಂತ್ರಣ ಸಂದೇಶಗಳನ್ನು ಕಳುಹಿಸಿ ಸ್ವೀಕರಿಸುತ್ತದೆ.

### ಹೋಸ್ಟ್ ಕೀ ನೀತಿ

`HostKeyPolicy` ಅನ್ನು `~/.ssh/known_hosts` ನ ಸಹಿ ಪರಿಶೀಲನೆ ವರ್ತನೆಯನ್ನು ನಿಯಂತ್ರಿಸುತ್ತದೆ: `Strict` ಕಟ್ಟುನಿಟ್ಟಾಗಿ ಹೊಂದಿಸುತ್ತದೆ, `AcceptNew` ಮೊದಲ ಬಾರಿಗೆ ವಿಶ್ವಾಸಾರ್ಹಗೊಳಿಸಿ ಬರೆಯುತ್ತದೆ, `Insecure` ಪರಿಶೀಲನೆಯನ್ನು ಹಾಕಿಸುತ್ತದೆ.
