# દૂરસ્થ નિયંત્રણ પૃષ્ઠનું ટ્રાન્સમિશન

`mpath-ssh` એ `hio` એસિંક્રોનસ રનટાઇમ પર સીધું જ SSHv2 પ્રોટોકોલ સ્ટેક અમલમાં મૂકે છે, જે બાહ્ય `ssh` સબપ્રોસેસ અથવા `tokio` પર નિર્ભર નથી. તે દૂરસ્થ સિસ્ટમ પર સર્વર શરૂ કરી શકે છે અને સ્ટાન્ડર્ડ ઇનપુટ-આઉટપુટ દ્વારા [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) કન્ટ્રોલ સિગ્નલિંગ પાસ કરી શકે છે.

`curve25519-sha256` કી એક્સચેન્જ, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` અને `aes128-gcm@openssh.com` ઑથેન્ટિકેટેડ એન્ક્રિપ્શન, OpenSSH કન્ફિગરેશન તથા `known_hosts` હોસ્ટ વેરિફિકેશન, અને `ssh-agent`, કી ફાઇલો તથા પાસવર્ડ ઑથેન્ટિકેશનને સપોર્ટ કરે છે.

## ઉપયોગ અને ઇન્ટરફેસ

```rust
//! દૂરસ્થ ટાર્ગેટનું વિશ્લેષણ કરવાનું, OpenSSH કન્ફિગરેશન નિયમો વાંચવાનું, દૂરસ્થ કમાન્ડને એસ્કેપ કરવાનું અને `SshTarget` ઇનિશિયલાઇઝ કરવાનું દર્શાવે છે.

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

### દૂરસ્થ ટાર્ગેટ વિશ્લેષણ

`parse_remote_spec` એ `user@host:path`, `[ipv6]:path` અને `ssh://` સ્વરૂપોનું વિશ્લેષણ કરે છે. `SshTarget` એ `~/.ssh/config` (`ProxyJump` અને `RequestTTY` સહિત) તથા કમાન્ડ-લાઇન ઓવરરાઇટ પેરામીટરને સંયોજિત કરીને અંતિમ કનેક્શન ટાર્ગેટ બનાવે છે.

### SSH ક્લાઇન્ટ અને એક્ઝિક્યુશન ચેનલ

`SshClient` એ `hio` એસિંક્રોનસ TCP સ્ટ્રીમના આધારે ટ્રાન્સમિશન હેન્ડશેક પૂર્ણ કરે છે અને કી ફાઇલ, `ssh-agent` અથવા પાસવર્ડ ઑથેન્ટિકેશનને સપોર્ટ કરે છે (`SshAuthConfig`ના `Debug` આઉટપુટમાં સંપૂર્ણ ડિસેન્સિટાઇઝેશન થાય છે; સેશન નષ્ટ થતાં AEAD, `Poly1305` અને `PadRng` કી મટેરિયલ શૂન્ય કરવામાં આવે છે).

`SshExecChannel` એક જ કનેક્શન પર દૂરસ્થ એક્ઝિક્યુશન ચેનલ ખોલે છે અને બાઇટ-વિન્ડો પ્રમાણે સ્ટાન્ડર્ડ સ્ટ્રીમને દ્વિદિશામાં વાંચે તથા લખે છે; તે ઇટરેટિવ મલ્ટિ-હોપ `ProxyJump` (ઊંડાઈની મહત્તમ મર્યાદા 8) અને ટ્રાન્સમિટ થયેલા બાઇટ્સ અથવા સમયગાળાના આધારે ક્લાઇન્ટ દ્વારા સક્રિય KEX કી રોટેશનને સપોર્ટ કરે છે. strict-KEX હેઠળ સીક્વન્સ નંબર રીસેટ થાય છે અને રાહ જોઈ રહેલા ટાસ્ક જાગૃત થાય છે. `test-util` ફીચર સક્રિય કરવાથી પુનઃપ્રયોજ્ય `MockSshServer` ટેસ્ટ સ્ટબ એક્સપોર્ટ કરી શકાય છે.

### કન્ટ્રોલ ચેનલ

- `SshControlChannel`：પ્રમાણિત `SshExecChannel` પર `ControlChannel` સ્થાપિત કરે છે, `MPCTL1\n` પ્રીફિક્સ ફ્રેમ વાંચે છે અને લંબાઈ-પ્રીફિક્સવાળા [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) કન્ટ્રોલ સંદેશો પાઠવે તથા પ્રાપ્ત કરે છે; દૂરસ્થ સિસ્ટમમાં એક્ઝિક્યુટેબલ ફાઇલ ગેરહાજર હોય તો (એક્ઝિટ કોડ 127) ઇન્સ્ટોલેશન સૂચન સાથે ત્રુટિ પાછી આપે છે.
- `StdioControlChannel`：સર્વર સ્તરે અમલમાં મૂકાયેલું ચેનલ છે, જે સ્ટાન્ડર્ડ ઇનપુટ-આઉટપુટ પાઇપના આધારે 4-બાઇટ બિગ-એન્ડિયન લંબાઈ-પ્રીફિક્સવાળા [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) કન્ટ્રોલ સંદેશો પાઠવે તથા પ્રાપ્ત કરે છે.

### હોસ્ટ કી નીતિ

`HostKeyPolicy` એ `~/.ssh/known_hosts`ના સાઇનેચર વેરિફિકેશન વર્તન નિયંત્રિત કરે છે: `Strict` કડક મેળ ખવાડે છે, `AcceptNew` પહેલી વાર વિશ્વાસ મૂકીને એને લખે છે અને `Insecure` વેરિફિકેશન બાકાત રાખે છે.
