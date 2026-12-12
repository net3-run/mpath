# தொலைநிலை கட்டுப்பாட்டு மேற்பரப்பு பரிமாற்றம்

`mpath-ssh` என்பது `hio` அசிங்க்ரனஸ் இயக்கநேரத்தில் SSHv2 ப்ரோடோகால் அடுக்குகளை நேரடியாக செயல்படுத்துகிறது; வெளிப்புற `ssh` துணைச் செயலியையோ `tokio`-வையோ சார்ந்திராது. இது தொலைதூரத்தில் சர்வரைத் தொடங்கி, தரநிலை உள்ளீடு-வெளியீடு வழியாக [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) கட்டுப்பாட்டுச் சிக்னலிங்கைப் பரிமாற முடியும்.

`curve25519-sha256` சாவிப் பரிமாற்றம், `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` மற்றும் `aes128-gcm@openssh.com` அங்கீகார-குறியாக்கம், OpenSSH அமைப்புகள் மற்றும் `known_hosts` இயந்திரச் சரிபார்ப்பு, அத்துடன் `ssh-agent`, சாவிக் கோப்புகள் மற்றும் கடவுச்சொல் அங்கீகாரம் ஆகியவற்றை ஆதரிக்கிறது.

## பயன்பாடு மற்றும் இடைமுகங்கள்

```rust
//! தொலைதூர இலக்கைப் பகுப்பாய்வு செய்து, OpenSSH அமைப்பு விதிகளைப் படித்து, தொலைதூர உத்தரவுகளை எஸ்கேப் செய்து, `SshTarget`-ஐ ஆரம்பிப்பதை விளக்குகிறது.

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

### தொலைதூர இலக்குப் பகுப்பாய்வு

`parse_remote_spec` என்பது `user@host:path`, `[ipv6]:path` மற்றும் `ssh://` வடிவங்களைப் பகுப்பாய்வு செய்கிறது. `SshTarget` என்பது `~/.ssh/config`-ஐ (`ProxyJump` மற்றும் `RequestTTY` உட்பட) கட்டளை வரி மீளெழுத்து அளவுருக்களுடன் இணைத்து, இறுதி இணைப்பு இலக்கை உருவாக்குகிறது.

### SSH வாடிக்கையாளர் மற்றும் செயல்பாட்டுச் சேனல்

`SshClient` என்பது `hio` அசிங்க்ரனஸ் TCP ஸ்ட்ரீமை அடிப்படையாகக் கொண்டு பரிமாற்ற ஹேண்ட்ஷேக்கை நிறைவு செய்கிறது; சாவிக் கோப்பு, `ssh-agent` அல்லது கடவுச்சொல் அங்கீகாரத்தை ஆதரிக்கிறது (`SshAuthConfig`-இன் `Debug` வெளியீடு முழுமையாக மறைமுகப்படுத்தப்படுகிறது; செயலி முடிவடையும்போது AEAD, `Poly1305` மற்றும் `PadRng` சாவிப் பொருள்கள் பூஜ்யமாக்கப்படுகின்றன).

`SshExecChannel` ஒரே இணைப்பில் தொலைதூர செயல்பாட்டுச் சேனலைத் திறந்து, பைட்டு ஜன்னல் அடிப்படையில் தரநிலை ஸ்ட்ரீம்களை இருதிசைகளிலும் படித்து எழுதுகிறது; தொடர்ச்சியான பல-தாவல் `ProxyJump`-ஐ (ஆழ வரம்பு 8) மற்றும் பரிமாற்றப்பட்ட பைட்டுகள் அல்லது நேர அளவுகளின் அடிப்படையில் வாடிக்கையாளர் முன்வந்து KEX சாவி மாற்றத்தை ஆதரிக்கிறது; strict-KEX நிலையில் எண்ணிக்கை மீட்டமைக்கப்பட்டு, காத்திருக்கும் பணிகள் எழுப்பப்படுகின்றன. `test-util` அம்சம் இயக்கப்பட்டால், மறுபயன்பாட்டுக்கான `MockSshServer` சோதனைப் பதிலாக்கத்தை ஏற்றுமதி செய்யலாம்.

### கட்டுப்பாட்டுச் சேனல்

- `SshControlChannel`: அங்கீகரிக்கப்பட்ட `SshExecChannel` மீது `ControlChannel`-ஐ நிறுவி, `MPCTL1\n` முன்னோடி ஃபிரேமைப் படித்து, நீள முன்னொட்டுடைய [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) கட்டுப்பாட்டுச் செய்திகளை அனுப்பிப் பெறுகிறது; தொலைதூரத்தில் செயல்படுத்தத்தக்க கோப்பு இல்லையெனில் (வெளியேற்றக் குறியீடு 127), நிறுவல் சுட்டுரைப் பிழையைத் திருப்பி அனுப்புகிறது.
- `StdioControlChannel`: சர்வர் செயல்பாடு; தரநிலை உள்ளீடு-வெளியீடு குழாய்களை அடிப்படையாகக் கொண்டு, 4-பைட்டு பெரிய-எண்டியன் நீள முன்னொட்டுடைய [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) கட்டுப்பாட்டுச் செய்திகளை அனுப்பிப் பெறுகிறது.

### இயந்திரச் சாவி கொள்கை

`HostKeyPolicy` என்பது `~/.ssh/known_hosts`-இன் கையொப்பச் சரிபார்ப்பு நடத்தையைக் கட்டுப்படுத்துகிறது: `Strict` கண்டிப்பாகப் பொருந்துதல், `AcceptNew` முதல்முறை நம்பிக்கையுடன் எழுதுதல், `Insecure` சரிபார்ப்பைத் தவிர்த்தல்.
