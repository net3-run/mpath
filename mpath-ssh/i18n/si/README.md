# දුරස්ථ පාලන මුහුණත් සම්ප්‍රේෂණය

`mpath-ssh` විසින් `hio` අසමකාලීන ක්‍රියාකාරී පදනම මත SSHv2 ප්‍රොටෝකෝල තීරුව සෘජුවම ක්‍රියාත්මක කරන අතර, එය බාහිර `ssh` උප-ප්‍රක්‍රියාවක් හෝ `tokio` මත රඳා නොපවතී. එය දුරස්ථ පැත්තේ සේවාදායකයක් ආරම්භ කර, ප්‍රමිත ආදාන-ප්‍රතිදාන හරහා [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) පාලන සංඥා සම්ප්‍රේෂණය කළ හැකිය.

`curve25519-sha256` යතුරු හුවමාරුව, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` සහ `aes128-gcm@openssh.com` සත්‍යාපිත සංකේතනය, OpenSSH වින්‍යාස සහ `known_hosts` සත්තා පරීක්ෂාව, එමෙන්ම `ssh-agent`, යතුරු ගොනු සහ රහස්වචන සත්‍යාපනය සඳහා සහාය දක්වයි.

## භාවිතය සහ අතුරුමුහුණත්

```rust
//! දුරස්ථ ඉලක්කය විශ්ලේෂණය කිරීම, OpenSSH වින්‍යාස නීති කියවීම, දුරස්ථ විධාන ඉවත්-අක්ෂරීකරණය කිරීම සහ `SshTarget` ආරම්භ කිරීම පෙන්වා දෙයි.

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

### දුරස්ථ ඉලක්ක විශ්ලේෂණය

`parse_remote_spec` විසින් `user@host:path`, `[ipv6]:path` සහ `ssh://` ආකාර විශ්ලේෂණය කරයි. `SshTarget` විසින් `~/.ssh/config` (`ProxyJump` සහ `RequestTTY` ඇතුළුව) සහ පෙළ-විධාන ආවරණ පරාමිති ඒකාබද්ධ කර අවසාන සම්බන්ධතා ඉලක්කය නිර්මාණය කරයි.

### SSH පාරිභෝගිකයා සහ ක්‍රියාත්මක නාලිකාව

`SshClient` විසින් `hio` අසමකාලීන TCP ප්‍රවාහය මත පදනම්ව සම්ප්‍රේෂණ හැන්ඩ්ෂේක් සම්පූර්ණ කරයි. එය යතුරු ගොනු, `ssh-agent` හෝ රහස්වචන සත්‍යාපනයට සහාය දක්වයි (`SshAuthConfig` හි `Debug` ප්‍රතිදානය සම්පූර්ණයෙන්ම සංවේදී තොරතුරු ඉවත් කරයි; සැසිය විනාශ වන විට AEAD, `Poly1305` සහ `PadRng` යතුරු ද්‍රව්‍ය

`SshExecChannel` එකම සම්බන්ධතාවයක් මත දුරස්ථ ක්‍රියාත්මක කිරීමේ නාලිකාවක් විවෘත කර, බයිට් ඉතියර් අනුව ද්විමාර්ගිකව ප්‍රමිත ප්‍රවාහ කියවීම සහ ලිවීම සිදු කරයි; පුනරාවර්තී බහු-පැන්න `ProxyJump` (උපරිම ගැඹුර 8) සහ සම්ප්‍රේෂණ බයිට් හෝ කාලය අනුව ක්‍රියාත්මක වන පාරිභෝගික-ක්‍රියාකාරී KEX යතුරු පරිවර්තනය සඳහා සහාය දක්වයි; strict-KEX යටතේ අනුක්‍රම අංක ප්‍රතිස්ථාපනය වී බලා සිටින කාර්යයන් අවදි කරයි. `test-util` විශේෂාංගය සක්‍රිය කළහි ප්‍රතිනිර්මාණය කළ හැකි `MockSshServer` පරීක්ෂණ විකල්පයක් අපනයනය කළ හැකිය.

### පාලන නාලිකා

- `SshControlChannel`: සත්‍යාපිත `SshExecChannel` එකක් මත `ControlChannel` එකක් ස්ථාපනය කර, `MPCTL1\n` ආරම්භක ෆ්‍රේමය කියවා, දිග පූර්වප්‍රකාශක සහිත [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) පාලන පණිවිඩ යවා කියවයි; දුරස්ථ පැත්තේ ක්‍රියාත්මක කළ හැකි ගොනුවක් නොමැති විට (නික්මීමේ කේතය 127) ස්ථාපන ඉඟි දෝෂයක් ආපසු ලබා දෙයි.
- `StdioControlChannel`: සේවාදායක ක්‍රියාන්විතයක්; ප්‍රමිත ආදාන-ආදාන පයිප්ප මත පදනම් වී, බයිට් 4ක මහා-අන්ත දිග පූර්වප්‍රකාශක සහිත [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) පාලන පණිවිඩ යවා කියවයි.

### ප්‍රධාන යන්ත්‍ර යතුරු උපායමාර්ගය

`HostKeyPolicy` මඟින් `~/.ssh/known_hosts` හි අත්සන් පරීක්ෂා හැසිරීම පාලනය කරයි: `Strict` දැඩි සමානතාව, `AcceptNew` පළමු වරට විශ්වාස කර ලිවීම, `Insecure` පරීක්ෂාව අදිත්‍ය කිරීම.
