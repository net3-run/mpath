# ការផ្ទេរតាមផ្ទៃបញ្ជាពីចម្ងាយ

`mpath-ssh` អនុវត្តស្តេកក្បួន SSHv2 ដោយផ្ទាល់លើប្រព័ន្ធដំណើរការអសមកាល `hio` ដោយមិនពឹងផ្អែកលើដំណើរការរង `ssh` ខាងក្រៅ ឬ `tokio` ឡើយ។ វាអាចបើកម៉ាស៊ីនមេនៅចម្ងាយ ហើយផ្ទេរសញ្ញាបញ្ជា [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) តាមរយៈអ៊ីនពុត និងអាউតពុតស្តង់ដារ។

គាំទ្រការដូរគន្លឹះ `curve25519-sha256` ការអ៊ិនគ្រីបបញ្ជាក់អត្តសញ្ញាណ `chacha20-poly1305@openssh.com`、`aes256-gcm@openssh.com` និង `aes128-gcm@openssh.com` ការកំណត់ OpenSSH និងការផ្ទៀងផ្ទាត់ម៉ាស៊ីន `known_hosts` ព្រមទាំង `ssh-agent` ឯកសារគន្លឹះ និងការបញ្ជាក់អត្តសញ្ញាណដោយពាក្យសម្ងាត់។

## ការប្រើប្រាស់ និងចំណុចប្រទាក់

```rust
//! បង្ហាញពីការវិភាគគោលដៅចម្ងាយ ការអានច្បាប់កំណត់ OpenSSH ការប្រែសម្រួលបញ្ជាចម្ងាយ និងការចាប់ផ្តើម `SshTarget`។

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

### ការវិភាគគោលដៅចម្ងាយ

`parse_remote_spec` វិភាគទម្រង់ `user@host:path`、`[ipv6]:path` និង `ssh://`។ `SshTarget` រួមបញ្ចូល `~/.ssh/config`（រួមទាំង `ProxyJump` និង `RequestTTY`）ជាមួយប៉ារ៉ាម៉ែត្រជំនួសពីបន្ទាត់បញ្ជា ដើម្បីបង្កើតគោលដៅតភ្ជាប់ចុងក្រោយ។

### អតិថិជន SSH និងឆានែលប្រតិបត្តិការ

`SshClient` បញ្ចប់ការតភ្ជាប់ដោយផ្អែកលើហ្វ្លូ TCP អសមកាល `hio` ហើយគាំទ្រការបញ្ជាក់អត្តសញ្ញាណដោយឯកសារគន្លឹះ `ssh-agent` ឬពាក្យសម្ងាត់（ការបញ្ចេញលទ្ធផល `Debug` របស់ `SshAuthConfig` លបបាំងព័ត៌មានទាំងអស់ ហើយលុបសុញ្ញាការណ៍គន្លឹះ AEAD、`Poly1305` និង `PadRng` នៅពេលបំផ្លាញសេសិន）。

`SshExecChannel` បើកឆានែលប្រតិបត្តិការចម្ងាយលើតភ្ជាប់តែមួយ ដោយអាន និងសរសេរហ្វ្លូស្តង់ដារទាំងពីរទិសតាមបង្អួចបៃត៍៖ វាគាំទ្រ `ProxyJump` ពហុជំហានបែបបន្តបន្ទាប់（កម្រិតជ្រៅអតិបរមា 8）និងការប្តូរគន្លឹះ KEX ដោយសកម្មពីអតិថិជន ដែលត្រូវបានជំរុញដោយបៃត៍ផ្ទេរ ឬរយៈពេល។ ក្រោម strict-KEX លេខលំដាប់ត្រូវបានកំណត់ឡើងវិញ ហើយការងារដែលកំពុងរង់ចាំត្រូវបានបញ្ជូនឱ្យបន្ត។ ការបើកលក្ខណៈ `test-util` អាចនាំចេញ `MockSshServer` ជំនួសសម្រាប់ធ្វើតេស្តដែលអាចប្រើឡើងវិញបាន។

### ឆានែលបញ្ជា

- `SshControlChannel`៖ បង្កើត `ControlChannel` លើ `SshExecChannel` ដែលបានបញ្ជាក់អត្តសញ្ញាណរួច អានក្របខណ្ឌដែលមានប្រាវ `MPCTL1\n` នៅខាងមុខ ហើយផ្ញើទទួលសារបញ្ជា [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ដែលមានប្រវែងនៅខាងមុខ៖ នៅពេលម៉ាស៊ីនចម្ងាយខ្វះឯកសារអាចប្រតិបត្តិបាន（កូដចាកចេញ 127）វានឹងត្រឡប់កំហុសដែលមានសារណែនាំសម្រាប់ដំឡើង។
- `StdioControlChannel`៖ ការអនុវត្តនៅខាងម៉ាស៊ីនមេ ដែលផ្អែកលើបំពង់អ៊ីនពុត និងអាউតពុតស្តង់ដារ ដើម្បីផ្ញើទទួលសារបញ្ជា [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ដែលមានប្រវែង 4 បៃត៍ទម្រង់ធំនៅខាងមុខ។

### យុទ្ធសាស្ត្រគន្លឹះម៉ាស៊ីន

`HostKeyPolicy` គ្រប់គ្រងការផ្ទៀងផ្ទាត់អត្តសញ្ញាណរបស់ `~/.ssh/known_hosts`៖ `Strict` ផ្ទៀងផ្ទាត់យ៉ាងតឹងរ៉ឹង ៎ `AcceptNew` ទទួលស្គាល់ជាលើកដំបូង និងសរសេរទុក ៎ `Insecure` លុបចោលការផ្ទៀងផ្ទាត់។
