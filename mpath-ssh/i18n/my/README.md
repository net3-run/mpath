# အဝေးမှ ထိန်းချုပ်မှုမျက်နှာပြင် ပို့ဆောင်ရေး

`mpath-ssh` သည် `hio` အဆင့်မတူဆောင်ရွက်မှု ပလက်ဖောင်းပေါ်တွင် SSHv2 ပရိုတိုကောစတက်ကို တိုက်ရိုက်အကောင်အထည်ဖော်ထားပြီး၊ ပြင်ပ `ssh` လက်အောက်ခံပရိုဆက် သို့မဟုတ် `tokio` ကို မမှီခိုပါ။ ၎င်းသည် အဝေးရှိဘက်တွင် ဆာဗာကို စတင်နိုင်ပြီး စံဝင်ထွက်များမှတစ်ဆင့် [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) ထိန်းချုပ်မှုအချက်ပြများကို ပို့ဆောင်နိုင်သည်။

`curve25519-sha256` အသရေဖလှယ်မှု၊ `chacha20-poly1305@openssh.com`၊ `aes256-gcm@openssh.com` နှင့် `aes128-gcm@openssh.com` အတည်ပြုချုပ်ခြင်း၊ OpenSSH ချိန်ညှိမှုနှင့် `known_hosts` ဟိုက်စ်စစ်ဆေးမှု၊ ထို့ပြင် `ssh-agent`၊ အသရေဖိုင်နှင့် ဖြတ်သားစကားရည် အတည်ပြုမှုတို့ကို ပံ့ပိုးသည်။

## အသုံးပြုမှုနှင့် အင်တာဖေ့စ်များ

```rust
//! အဝေးရှိပစ်မှတ်ကို ဖတ်ရှုခြင်း၊ OpenSSH ချိန်ညှိမှုစည်းမျဉ်းများကို ဖတ်ရှုခြင်း၊ အဝေးရှိအမိန့်များကို အထူးအက္ခရာပြောင်းခြင်းနှင့် `SshTarget` ကို စတင်ခြင်းတို့ကို ဖော်ပြထားသည်။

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

### အဝေးရှိပစ်မှတ် ဖတ်ရှုခြင်း

`parse_remote_spec` သည် `user@host:path`၊ `[ipv6]:path` နှင့် `ssh://` ပုံစံများကို ဖတ်ရှုသည်။ `SshTarget` သည် `~/.ssh/config` (ထဲတွင် `ProxyJump` နှင့် `RequestTTY` ပါဝင်သည်) နှင့် ကွန်မန်းလိုင်း ဖုံးကွယ်ပါရာမီတာများကို ပေါင်းစပ်၍ နောက်ဆုံးချိတ်ဆက်ရမည့် ပစ်မှတ်ကို ဖန်တီးသည်။

### SSH ဖောက်သည်နှင့် အကောင်အထည်ဖော်မှု ချန်နယ်

`SshClient` သည် `hio` အဆင့်မတူဆောင်ရွက်မှု TCP စီးဆင်းမှုအပေါ် အခြေခံ၍ ပို့ဆောင်မှုလက်ချုပ်ချိတ်မှုကို ပြီးစီးစေပြီး၊ အသရေဖိုင်၊ `ssh-agent` သို့မဟုတ် ဖြတ်သားစကားရည် အတည်ပြုမှုတို့ကို ပံ့ပိုးသည် (`SshAuthConfig` ၏ `Debug` ထုတ်လွှတ်မှုတွင် အချက်အလက်အားလုံးကို ဖုံးကွယ်ထားပြီး၊ ဆက်သွယ်မှုဖျက်သိမ်းသည့်အခါ AEAD၊ `Poly1305` နှင့် `PadRng` အသရေပစ္စည်းများကို သုညပြန်သတ်သည်)။

`SshExecChannel` သည် တစ်ခုတည်းသော ချိတ်ဆက်မှုပေါ်တွင် အဝေးရှိအကောင်အထည်ဖော်မှု ချန်နယ်တစ်ခုကို ဖွင့်ပြီး၊ ဘိုက်တစ်ခုစီ၏ ဝင်းဒိုးအရ စံစီးဆင်းမှုများကို နှစ်ဖက်စလုံး ဖတ်ရေးနိုင်သည်။ အဆင့်ဆင့် ခုန်သွားနိုင်သော `ProxyJump` (အနက်ဆုံးအဆင့် 8) နှင့် ပို့ဆောင်သည့် ဘိုက်အရေအတွက် သို့မဟုတ် အချိန်အရ စတင်သော ဖောက်သည်ဘက်မှ KEX အသရေပြောင်းလဲမှုတို့ကို ပံ့ပိုးသည်။ strict-KEX အောက်တွင် အစဉ်ကိန်းကို ပြန်လည်သတ်မှတ်ပြီး စောင့်ဆိုင်းနေသော လုပ်ငန်းများကို နိုးထစေသည်။ `test-util` လက္ခဏာကို ဖွင့်ထားပါက ပြန်လည်အသုံးပြုနိုင်သော `MockSshServer` စမ်းသပ်မှုအစားထိုးကို တင်ပြနိုင်သည်။

### ထိန်းချုပ်မှု ချန်နယ်

- `SshControlChannel`：အတည်ပြုပြီးသော `SshExecChannel` ပေါ်တွင် `ControlChannel` တစ်ခုကို တည်ဆောက်ပြီး၊ `MPCTL1\n` ရှေ့ပြေးဖရိမ်ကို ဖတ်ရှုကာ အလျားကို ရှေ့တွင်ဖော်ပြထားသော [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ထိန်းချုပ်မှုသတင်းစာများကို လက်ခံပို့ဆောင်သည်။ အဝေးရှိဘက်တွင် အကောင်အထည်ဖော်နိုင်သော ဖိုင်မရှိပါက (ထွက်ခွာမှုကုဒ် 127) တပ်ဆင်ရန်ညွှန်ကြားချက်အမှားကို ပြန်ပို့သည်။
- `StdioControlChannel`：ဆာဗာဘက် အကောင်အထည်ဖော်မှုဖြစ်ပြီး၊ စံဝင်ထွက် ပိုက်လိုင်းများအပေါ် အခြေခံ၍ ဘိုက် 4 ခုသော အကြီးစားအဆုံး အလျားရှေ့ပြေးပါသည့် [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ထိန်းချုပ်မှုသတင်းစာများကို လက်ခံပို့ဆောင်သည်။

### ဟိုက်စ်အသရေ မူဝါဒ

`HostKeyPolicy` သည် `~/.ssh/known_hosts` ၏ အသရေစာချုပ်စစ်ဆေးမှုပုံစံကို ထိန်းချုပ်သည်：`Strict` သည် တိကျစွာ ကိုက်ညီမှုကို တင်းကျပ်စွာ စစ်ဆေးသည်၊ `AcceptNew` သည် ပထမဆုံးအကြိမ် ယုံကြည်ပြီး ရေးသွင်းသည်၊ `Insecure` သည် စစ်ဆေးမှုကို လျစ်လျူရှုသည်။
