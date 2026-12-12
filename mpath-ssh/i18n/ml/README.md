# ദൂരനിയന്ത്രണ ഇന്റർഫേസ് ട്രാൻസ്മിഷൻ

`mpath-ssh` `hio` അസിങ്ക്രണസ് റൺടൈമിൽ നേരിട്ട് SSHv2 പ്രോട്ടോക്കോൾ സ്റ്റാക്ക് നടപ്പിലാക്കുന്നു; പുറത്തുള്ള `ssh` സബ്‌പ്രോസസ്സിനെയോ `tokio`-യെയോ ആശ്രയിക്കുന്നില്ല. ഇത് ദൂരസ്ഥ സെർവർ ആരംഭിച്ച്, സ്റ്റാൻഡേർഡ് ഇൻപുട്ട്-ഔട്ട്പുട്ട് വഴി [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) നിയന്ത്രണ സിഗ്നലുകൾ കൈമാറാൻ കഴിയും.

`curve25519-sha256` കീ എക്സ്ചേഞ്ച്, `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com`, `aes128-gcm@openssh.com` ആഥന്റികേറ്റഡ് എൻക്രിപ്ഷൻ, OpenSSH കോൺഫിഗറേഷനും `known_hosts` ഹോസ്റ്റ് പരിശോധനയും, `ssh-agent`, കീ ഫയലുകൾ, പാസ്‌വേഡ് ആഥന്റികേഷൻ എന്നിവ പിന്തുണയ്ക്കുന്നു.

## ഉപയോഗവും ഇന്റർഫേസുകളും

```rust
//! ദൂരസ്ഥ ലക്ഷ്യം പാർസ് ചെയ്യുക, OpenSSH കോൺഫിഗറേഷൻ നിയമങ്ങൾ വായിക്കുക, ദൂരസ്ഥ കമാൻഡുകൾ എസ്കേപ്പ് ചെയ്യുക, `SshTarget` ഇനിഷ്യലൈസ് ചെയ്യുക എന്നിവ പ്രദർശിപ്പിക്കുന്നു.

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

### ദൂരസ്ഥ ലക്ഷ്യ പാർസിങ്

`parse_remote_spec` `user@host:path`, `[ipv6]:path`, `ssh://` എന്നീ രൂപങ്ങൾ പാർസ് ചെയ്യുന്നു. `~/.ssh/config`-ലെ (`ProxyJump`, `RequestTTY` ഉൾപ്പെടെ) കോൺഫിഗറേഷനും കമാൻഡ്-ലൈൻ ഓവർറൈറ്റ് പാരാമീറ്ററുകളും സംയോജിപ്പിച്ച് `SshTarget` അന്തിമ കണക്ഷൻ ലക്ഷ്യം സൃഷ്ടിക്കുന്നു.

### SSH ക്ലയന്റും എക്സിക്യൂഷൻ ചാനലും

`SshClient` `hio` അസിങ്ക്രണസ് TCP സ്ട്രീമിനെ അടിസ്ഥാനമാക്കി ട്രാൻസ്മിഷൻ ഹാൻഡ്‌ഷേക്ക് പൂർത്തിയാക്കുന്നു; കീ ഫയൽ, `ssh-agent`, പാസ്‌വേഡ് ആഥന്റികേഷൻ എന്നിവ പിന്തുണയ്ക്കുന്നു (`SshAuthConfig`-ന്റെ `Debug` ഔട്ട്പുട്ട് പൂർണമായി സെൻസറിറ്റീവ് ഡാറ്റ നീക്കംചെയ്തതാണ്; സെഷൻ നശിക്കുമ്പോൾ AEAD, `Poly1305`, `PadRng` കീ മെറ്റീരിയലുകൾ ശൂന്യമാക്കുന്നു).

`SshExecChannel` ഒരൊറ്റ കണക്ഷനിൽ ദൂരസ്ഥ എക്സിക്യൂഷൻ ചാനൽ തുറന്ന്, ബൈറ്റ് വിൻഡോ അനുസരിച്ച് സ്റ്റാൻഡേർഡ് സ്ട്രീമുകളിൽ ഇരുദിശയിലും വായനയും എഴുത്തും നടത്തുന്നു; ഇറ്ററേറ്റീവ് മൾട്ടി-ഹോപ്പ് `ProxyJump` (അധിക്കൂട്ടം 8 വരെ), ട്രാൻസ്മിറ്റ് ചെയ്ത ബൈറ്റുകളോ സമയമോ അടിസ്ഥാനമാക്കിയുള്ള ക്ലയന്റ്-ആക്ടിവേറ്റഡ് KEX കീ റൊട്ടേഷൻ എന്നിവ പിന്തുണയ്ക്കുന്നു. strict-KEX സാഹചര്യത്തിൽ സീക്വൻസ് നമ്പർ റീസെറ്റ് ചെയ്ത് കാത്തിരിക്കുന്ന ടാസ്കുകളെ ഉണർത്തുന്നു. `test-util` ഫീച്ചർ സജീവമാക്കിയാൽ പുനഃഉപയോഗിക്കാവുന്ന `MockSshServer` ടെസ്റ്റ് സ്റ്റബ് എക്സ്പോർട്ട് ചെയ്യാം.

### നിയന്ത്രണ ചാനൽ

- `SshControlChannel`: പ്രമാണീകരിച്ച `SshExecChannel`-ൽ `ControlChannel` സ്ഥാപിക്കുക, `MPCTL1\n` ലീഡിംഗ് ഫ്രെയിം വായിക്കുക, നീള-പ്രീഫിക്സുള്ള [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) നിയന്ത്രണ സന്ദേശങ്ങൾ അയയ്ക്കുകയും സ്വീകരിക്കുകയും ചെയ്യുക; ദൂരവേനുള്ള സംവിധാനത്തിൽ റൺനബിൾ ഫയൽ ഇല്ലെങ്കിൽ (എക്സിറ്റ് കോഡ് 127) ഇൻസ്റ്റാളേഷൻ നിർദേശ പിശക് തിരികെ നൽകുന്നു.
- `StdioControlChannel`: സെർവർ-സൈഡ് നടപ്പിലാക്കൽ; സ്റ്റാൻഡേർഡ് ഇൻപുട്ട്-ഔട്ട്പുട്ട് പൈപ്പുകൾ ഉപയോഗിച്ച് 4-ബൈറ്റ് ബിഗ്-എൻഡിയൻ നീള-പ്രീഫിക്സുള്ള [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) നിയന്ത്രണ സന്ദേശങ്ങൾ അയയ്ക്കുകയും സ്വീകരിക്കുകയും ചെയ്യുന്നു.

### ഹോസ്റ്റ് കീ നയം

`HostKeyPolicy` `~/.ssh/known_hosts`-ന്റെ സിഗ്നേച്ചർ പരിശോധനാ പെരുമാറ്റം നിയന്ത്രിക്കുന്നു: `Strict` കർശനമായി പൊരുത്തപ്പെടുന്നു, `AcceptNew` ആദ്യം വിശ്വസിക്കുകയും രേഖപ്പെടുത്തുകയും ചെയ്യുന്നു, `Insecure` പരിശോധന ഒഴിവാക്കുന്നു.
