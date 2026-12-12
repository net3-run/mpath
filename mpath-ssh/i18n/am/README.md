# የርቀት ቁጥጥር ገጽ ማስተላለፍ

`mpath-ssh` በ`hio` አሲንክሮኒስ ማስኪያ ላይ SSHv2 ፕሮቶኮል ስታክን በቀጥታ ይተገብራል፤ ውጫዊ `ssh` ንዑስ ሂደት ወይም `tokio` ላይ አይመሠረትም። በርቀት ላይ አገልጋዩን ማስነሳት ይችላል፣ እንዲሁም በመደበኛ ግብዓትና ውጤት [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) የቁጥጥር ምልክቶችን ያስተላልፋል።

`curve25519-sha256` የቁልፍ ልውውጥን፣ `chacha20-poly1305@openssh.com`፣ `aes256-gcm@openssh.com` እና `aes128-gcm@openssh.com` የማረጋገጫ ምስጠራን፣ የOpenSSH አወቃቀርን እና የ`known_hosts` አስተናጋጅ ማረጋገጫን፣ እንዲሁም `ssh-agent`፣ የቁልፍ ፋይል እና የይለፍ ቃል ማረጋገጫን ይደግፋል።

## አጠቃቀም እና መገናኛዎች

```rust
//! የርቀት ዒላማን መተንተን፣ የOpenSSH አወቃቀር ደንቦችን ማንበብ፣ የርቀት ትእዛዞችን ማስወጣት እና `SshTarget`ን መጀመርን ያሳያል።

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

### የርቀት ዒላማ መተንተን

`parse_remote_spec` የ`user@host:path`፣ `[ipv6]:path` እና `ssh://` ቅርጾችን ይተነትናል። `SshTarget` የ`~/.ssh/config`ን (የ`ProxyJump` እና `RequestTTY`ን ጨምሮ) እና ከትእዛዝ መስመር የሚመጡ የማካካሻ መለኪያዎችን በማዋሃድ የመጨረሻውን የመገናኛ ዒላማ ይፈጥራል።

### የSSH ደንበኛ እና የማስፈጸም ቻናል

`SshClient` በ`hio` አሲንክሮኒስ TCP ፍሰት ላይ የመተላለፍ ማግበርን ያጠናቅቃል፤ የቁልፍ ፋይል፣ `ssh-agent` ወይም የይለፍ ቃል ማረጋገጫን ይደግፋል (የ`SshAuthConfig` `Debug` ውጤት ሙሉ በሙሉ ምስጢራዊ ሆኖ ይወጣል፤ ክፍለ ጊዜው ሲጠፋ የAEAD፣ `Poly1305` እና `PadRng` የቁልፍ መረጃዎች ወደ ዜሮ ይመለሳሉ)።

`SshExecChannel` በአንድ ግንኙነት ላይ የርቀት ማስፈጸም ቻናልን ይከፍታል፣ በባይት መስኮት መሠረት መደበኛ ፍሰቶችን በሁለት አቅጣጫ ያነባልና ይጽፋል፤ ተደጋጋሚ ባለብዙ ዝላይ `ProxyJump`ን (የጥልቀት ወሰን 8) እና በሚተላለፉ ባይቶች ወይም በጊዜ ቆይታ የሚቀሰቀስ የደንበኛ ተነሳሽ KEX የቁልፍ ሽያጭን ይደግፋል፤ በstrict-KEX ሁኔታ ተከታታይ ቁጥር ዳግም ይጀመራል፣ እንዲሁም በመጠበቅ ላይ ያሉ ተግባራት ይቀሰቀሳሉ። `test-util` ባህሪን በማንቃት እንደገና ጥቅም ላይ ሊውሉ የሚችሉ `MockSshServer` የሙከራ ምትኮችን መላክ ይቻላል።

### የቁጥጥር ቻናል

- `SshControlChannel`፦ በተረጋገጠ `SshExecChannel` ላይ `ControlChannel`ን ይመሥርታል፣ የ`MPCTL1\n` መነሻ ፍሬምን ያነባል፣ በርዝመት መነሻ የሚወሰኑ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) የቁጥጥር መልእክቶችን ይልካልና ይቀበላል፤ በርቀት ላይ የሚፈጸም ፋይል ከሌለ (የመውጫ ኮድ 127) የመጫን ማሳሰቢያ ስህተት ይመልሳል።
- `StdioControlChannel`፦ የአገልጋይ ትግበራ ሲሆን፣ በመደበኛ ግብዓትና ውጤት ቱቦ መሠረት 4 ባይት ትልቅ-ጫፍ የርዝመት መነሻ ያላቸውን [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) የቁጥጥር መልእክቶች ይልካልና ይቀበላል።

### የአስተናጋጅ ቁልፍ ፖሊሲ

`HostKeyPolicy` የ`~/.ssh/known_hosts` የፊርማ ማረጋገጫ ባህሪን ይቆጣጠራል፦ `Strict` በጥብቅ ያዛምዳል፣ `AcceptNew` ለመጀመሪያ ጊዜ ያምናል እና ይጽፋል፣ `Insecure` ማረጋገጫን ይዘልላል።
