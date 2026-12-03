# ပလက်ဖောင်းများစုံ လမ်းကြောင်းအများစု အားနည်းသော ကွန်ယက် ထရမင်လ်

`bbb` သည် ပလက်ဖောင်းများစုံ အားနည်းသော ကွန်ယက် အပြန်အလှန် ထရမင်လ်နှင့် တစ်ရိုးအမိန့် လုပ်ဆောင်ခြင်း ကိရိယာ ဖြစ်သည်။ ၎င်းသည် [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) ကို အသုံးပြု၍ SSH control plane bootstrap ကို အပြီးသတ်ပြီး ဝေးကွာသော ဆီးရှင်းကို အလိုအလျောက် launch လုပ်သည်၊ [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) ကို အသုံးပြု၍ ပြည်သူ့ကွန်ယက် IPv4 / IPv6၊ overlay ကွန်ယက်နှင့် LAN လမ်းကြောင်းလေးခု UDP hole-punching နှင့် shared TCP aggregation ကို တစ်ပြိုင်နက် ချဉ်းကပ်သည်၊ [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) က status sync၊ cursor style passthrough နှင့် ဒေသတွင်း key prediction ကို ပေးအပ်သည်။

ဆီးရှင်းအားလုံးသည် backend daemon process ၏ port pool တစ်ခုတည်းကို မျှဝေသည်။ Wi-Fi နှင့် cellular ကွန်ယက် ပြောင်းလဲခြင်း သို့မဟုတ် အချိန်နှင့်အမျှ ပြတ်တောက်မှုဖြစ်လျှင် အလိုအလျောက် hole-punching ပြန်လည်လုပ်ဆောင်ပြီး မူရင်း ဆီးရှင်းကို ပြန်လည်ထူထောင်မည်ဖြစ်ကာ ဝေးကွာသော ထရမင်လ်မှ ထွက်ခွာခြင်း သို့မဟုတ် `tmux` ကို reload လုပ်ခြင်း မလိုအပ်ပါ။

## ဖြစ်ဆောင်မှု နှိုင်းယှဉ်ချက်

${ ./bench/overview.md }

## တပ်ဆင်ခြင်း

နှစ်ဘက်လုံးတွင် `bbb` ကို တစ်ပြိုင်နက် လည်ပတ်ပါ။ ဤ repository တွင် build ပြီးနောက် `~/.config/action` အရ distribution ကို configure လုပ်နိုင်သလို၊ ဒေသတွင်း တိုက်ရိုက် compile လုပ်နိုင်သည် -

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## အသုံးပြုနည်း

အပြန်အလှန် login နှင့် တစ်ရိုးအမိန့် syntax သည် `ssh` နှင့် အတူတူပါပင်။ TTY နှင့် ဝေးကွာသော အမိန့်တွေ့ရှိရလျှင် SSH convention အရ PTY ကို အလိုအလျောက် allocate သို့မဟုတ် skip လုပ်သည်။

```bash
# ဝေးကွာသော ထရမင်လ် သို့ အပြန်အလှန် login
bbb user@host

# ဝေးကွာသော တစ်ရိုးအမိန့် လုပ်ဆောင်ခြင်း (PTY မ allocate လုပ်ပါ)
bbb user@host ls -la

# PTY ကို ကျေပန်းနင်း allocate လုပ်ပြီး ဝေးကွာသော အပြန်အလှန် program ထဲသို့ ဝင်ရောက်ခြင်း
bbb -t user@host tmux attach

# SSH မဖြတ်သန်းဘဲ ကြိုတင်သိထားသော daemon port နှင့် ဆီးရှင်း UUID သို့ တိုက်ရိုက် ချိတ်ဆက်ခြင်း
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# ဝေးကွာသော daemon process ကို ပြန်လည်စတင်ခြင်း (ဝေးကွာသော bbb ကို upgrade ပြီးနောက် လုပ်ဆောင်ပါ)
bbb --restart user@host

# ဒေသတွင်း daemon process ကိုသာ ပြန်လည်စတင်ခြင်း
bbb --restart

# ဒေသတွင်း bbb process၊ ချိတ်ဆက်မှုနှင့် hole-punching အခြေအနေ ကြည့်ရှုခြင်း
bbb --status

# ဝေးကွာသော host အခြေအနေကိုလည်း တစ်ပြိုင်နက် ကြည့်ရှုခြင်း (SSH ဖြင့် snapshot တစ်ခု fetch လုပ်ခြင်း)
bbb --status user@host

# စက် လက်ခံနိုင်သော output
bbb --status --json
```

client နှင့် ဝေးကွာသော `bbb` ၏ bootstrap protocol မတူညီပါက bootstrap အဆင့်တွင် version မကိုက်ညီကြောင်း တိုက်ရိုက် အသိပေးမည်ဖြစ်ပြီး တိတ်ဆိတ်စွာ downgrade မလုပ်ပါ။ နှစ်ဘက်လုံး binary များကို upgrade ပြီးနောက် `bbb --restart user@host` ဖြင့် ဝေးကွာသော daemon process ကို အသစ် binary ပြောင်းအသုံးပြုအောင် လုပ်ပါ။ restart လုပ်ခြင်းသည် ထို daemon process ပေါ်တွင် လက်ရှိ လည်ပတ်နေသော ဆီးရှင်းများကို terminate လုပ်မည်ဖြစ်သည်။

### ကော်မန်ဒ်လိုင်း parameters

- `-t`, `--tty` - ဝေးကွာသော အမိန့် ချင်းသတ်ထားသည်ဖြစ်စေ pseudo-terminal ကို ကျေပန်းနင်း allocate လုပ်သည်။
- `-T`, `--no-tty` - pseudo-terminal allocation ကို disable လုပ်သည်၊ `-t` နှင့် တစ်ပြိုင်နက် အသုံးပြု၍ မရပါ။
- `-p`, `--port <PORT>` - ဝေးကွာသော SSH port ကို override လုပ်သည်။
- `-i`, `--identity <PATH>` - SSH private key path ကို ချင်းသတ်သည်။
- `--ssh-host-key <POLICY>` - SSH host key policy ဖြစ်ပြီး `strict`၊ `accept-new` (default)၊ `no` များအနက် ရွေးချယ်နိုင်သည်။
- `--remote-bin <BIN>` - ဝေးကွာသောဘက်တွင် SSH ဖြင့် launch လုပ်သော `bbb` executable အမည်ဖြစ်ပြီး default သည် `bbb` ဖြစ်သည်။
- `--predict <MODE>` - ဒေသတွင်း echo prediction ဖြစ်ပြီး `always` (default)၊ `adaptive`၊ `never`၊ `experimental` များအနက် ရွေးချယ်နိုင်သည်။
- `--ports <N>` - address family တစ်ခုစီတွင် concurrent ဖြင့် bind လုပ်သော UDP port အရေအတွက်၊ အတိုင်းအတာ `1..=8`၊ default `4`။
- `--tcp-only` - UDP hole-punching ကို disable လုပ်ပြီး တိုက်ရိုက် shared TCP channel အသုံးပြုသည်။
- `--timeout <SEC>` - zero heartbeat နှင့် zero data packet ဆက်သွယ်မှု ချိန်အတွက် ဝေးကွာသော ဆီးရှင်း PTY ကို reclaim လုပ်သော စက္ကန့်အရေအတွက်၊ default `86400`၊ `0` ဖြစ်လျှင် reclaim မလုပ်ပါ။
- `--daemon-idle <SEC>` - ဆီးရှင်းအရေအတွက် သုညသို့ ကျသွားသည့်အခါ daemon process ထွက်ခွာပြီး socket ကို remove လုပ်သော စက္ကန့်အရေအတွက်၊ default `60`၊ `0` ဖြစ်လျှင် ကျိန်းသေ လည်ပတ်သည်။
- `--sock <PATH>` - ဒေသတွင်း user-level daemon process ၏ Unix socket path ကို override လုပ်သည်။
- `--restart` - user-level daemon process ကို ပြန်လည်စတင်သည်။ `[user@]host` ချင်းသတ်ထားလျှင် SSH ဖြင့် ထို host ကို ပြန်လည်စတင်ပြီး၊ မချင်းသတ်လျှင် ဒေသတွင်း ကြိတ်ကို ပြန်လည်စတင်သည်။
- `--direct <ADDR>` - SSH မဖြတ်သန်းဘဲ လက်ရှိ လည်ပတ်နေသော daemon process ၏ UDP/TCP endpoint သို့ တိုက်ရိုက် ချိတ်ဆက်သည်။
- `--uuid <HEX>` - `--direct` နှင့် တစ်ပြိုင်နက် အသုံးပြုသော 32-bit hexadecimal ဆီးရှင်း key။
- `--status` - ဒေသတွင်း daemon process နှင့် ဆီးရှင်း အခြေအနေ output လုပ်သည်။ `[user@]host` ချင်းသတ်ထားလျှင် ဝေးကွာသော အခြေအနေကိုလည်း output လုပ်သည်။
- `--json` - `--status` သို့မဟုတ် `--ls` ရလဒ်ကို JSON ဖြင့် output လုပ်သည်။
- `--daemon` - backend shared port daemon process mode ဖြင့် တိုက်ရိုက် စတင်သည်။
- `--serve-session` - standard input/output မှတဆင့် `MPCTL1` frame bootstrap ကို လုပ်ဆောင်ပြီး single session ကို user-level daemon process တွင် လက်ခံစေသည်။
- `--ls` - ဒေသတွင်း user-level daemon process ထဲရှိ active ဆီးရှင်းများကို enumerate လုပ်သည်။
- `--attach <ID>` - ဒေသတွင်း active ဆီးရှင်း၏ PTY သို့ ပြန်လည် ချိတ်ဆက်ပြီး frame 0 မှ full-screen sync လုပ်သည်။ TTY တွင် `Ctrl-^ d` ဖြင့် ဝေးကွာသော ဆီးရှင်းကို preserve လုပ်၍ detach လုပ်နိုင်ပြီး၊ `Ctrl-^ .` ဖြင့် disconnect လုပ်နိုင်သည်။
- `--kill <ID>` - ချင်းသတ်ထားသော 32-bit hexadecimal ဆီးရှင်း ID ရှိသော active ဆီးရှင်းကို terminate လုပ်သည်။

### အခြေအနေ ကြည့်ရှုခြင်း

`bbb --status` သည် process တစ်ခုစီမှ runtime directory သို့ ရေးသားသော versioned snapshot များကို ရယူသည်၊ default သည် `<socket 目录>/bbb-stat/<pid>.stat` ဖြစ်ပြီး စက္ကန့်တစ်ခုစီတွင် refresh လုပ်ကာ process ထွက်ခွာခြင်း သို့မဟုတ် 30 စက္ကန့် ဆက်သွယ်မှု ပြတ်တောက်ပါက clean up လုပ်သည်။ ထို့ကြောင့် -

- `--status` နှင့် daemon process အကြား IPC message အသစ် မရှိပါ၊ ထို့ကြောင့် protocol version coupling မရှိပါ။
- daemon process တိတ်ဆိတ်စွာ မတုံ့ပြန်ခြင်း (hang) သို့မဟုတ် network ပြန်လည်ရရှိခြင်း မတိုင်မီပင် အခြေအနေကို ပြန်လည်ရယူနိုင်သည်။
- snapshot volume သည် fixed upper limit ရှိပြီး path table အများဆုံး 32 entries၊ path အရေအတွက်နှင့် linear ဖြစ်စွာ ပြားထူမလာပါ။

Output သည် အပိုင်းသုံးအပိုင်းအဖြစ် ခွဲတွဲသည် - `daemon` သည် listening port များ၊ ဆီးရှင်းအရေအတွက်နှင့် idle exit strategy ကို enumerate လုပ်သည်။ `client` သည် peer၊ ဆီးရှင်းကြာရှည်မှု၊ stage၊ rtt/packet loss၊ cumulative send/receive နှင့် path အရေအတွက်ကို enumerate လုပ်သည်။ `paths` သည် slot အလိုက် lane type၊ status၊ rtt၊ packet loss၊ window၊ in-flight၊ cumulative send/receive နှင့် local/peer addresses များကို enumerate လုပ်သည်။ Terminal တွင် status အရ coloring လုပ်ပြီး၊ non-terminal သို့မဟုတ် `--json` မှာ plain text သို့မဟုတ် JSON output လုပ်သည်။

### အားနည်းသော ကွန်ယက် ပြန်လည်ထူထောင်ခြင်း

Recovery သည် default ဖြင့် ပွင့်ပြီး configuration မလိုပါ။ Client တစ်ခြမ်း 600 ms တိတ်ဆိတ်လျှင် ဆက်သွယ်မှု ပြတ်တောက်သည်ဟု ခန့်မှန်းပြီး အောက်ပါ ဖြစ်စဉ်အလိုက် ပြန်လည်ထူထောင်သည် -

1. ယခုနောက်ဆုံး သိထားသော candidate address များဖြင့် ပြန်လည် hole-punch လုပ်ခြင်း (UDP၊ 2.5 စက္ကန့် budget)။
2. တစ်ပြိုင်နက် peer ၏ shared TCP port သို့ တိုက်ရိုက် ချိတ်ဆက်ပြီး ဦးတည်သူက အနိုင်ရသည်။
3. အားလုံး မအောင်မြင်ပါက SSH မှတဆင့် ပြန်လည် bootstrap လုပ်သည် - ဝေးကွာသောဘက် `--serve-session` ကို launch လုပ်ပြီး၊ နှစ်ဘက်လုံး၏ ယခင်နောက်ဆုံး hole-punching profile များကို exchange လုပ်သည်။ Server က client ၏ နောက်ထပ် address သို့ ပြန်လည် hole-punch လုပ်ပြီး၊ ကွန်ရက်အသစ်ကို တစ်ခုတည်းသော mpath ဆီးရှင်းထဲသို့ hot-join လုပ်သည် (uuid မပြောင်းလဲ၊ ဝေးကွာသော PTY နှင့် stream status မပြောင်းလဲ)။

ဆက်သွယ်မှု ပြတ်တောက်ကြောင်း ခန့်မှန်းရန် အခြေခံသည် client ကရယူသော packet များဖြစ်သည်။ Idle ဆီးရှင်းများ မှားယွင်းစွာ ခန့်မှန်းခြင်းကို ကြိုတင်ရန်၊ daemon process သည် idle ဖြစ်စဉ် စက္ကန့်တစ်ခုစီတွင် status sync (PTY) သို့မဟုတ် 2-byte heartbeat (exec) ကို ချက်ချင်း ပို့ပြီး၊ client ၏ heartbeat တစ်ခုစီကို တိုက်ရိုက် တုံ့ပြန်သည်။ မှန်ကန်စွာ bidirectional silence ဖြစ်မှသာ recovery ဝင်သည်။ အဆင့် ၃ မှာ outbound TCP (SSH) ကို မူလအတိုင်း သုံး၍ candidate address များကို ပြန်လည် negotiate လုပ်ပြီး၊ server သည် တူညီသော uuid အတွက် `CreateSession` ကို idempotent ဖြစ်အောင် လုပ်ထားပြီး၊ hole-punch ကိုသာ ပြန်လည်လုပ်ကာ ဆီးရှင်းကို ပြန်လည် build မလုပ်ပါ။ Recovery တစ်ကြိမ်လုံး budget သည် စက္ကန့် 60 ဖြစ်ပြီး၊ မအောင်မြင်ပါက 2/3/5/8/10 စက္ကန့် backoff retry လုပ်သည်။

Server ဆီးရှင်း မရှိတော့သည့်အခါ (ဥပမာ ဝေးကွာသော `--timeout` ကုန်ဆုံးခြင်း သို့မဟုတ် daemon process restart ဖြစ်ခြင်း)၊ ပြန်လည် bootstrap လုပ်သည့်အခါ နောက်ထပ် ဆီးရှင်း ထူထောင်မည်ဖြစ်ပြီး၊ အဟောင်း link ၏ `conv_id` က ပြန်လည် မကိုက်ညီတော့ဘဲ recovery မအောင်မြင်မည်။ ဤအခါ `bbb --restart user@host` ဖြင့် clean up ပြီး reconnect လုပ်ပါ။

Diagnostic switches (normal အသုံးပြုမှုတွင် မချင်းသင့်) - `BBB_ROAM_TEST_SEC=<seconds>` ဖြင့် ဆီးရှင်း ထိုစက္ကန့်အထိ ရောက်သည့်အခါ recovery ကို တစ်ကြိမ် ကျေပန်းနင်း လုပ်စေသည်။ `BBB_ROAM_TEST_SSH_ONLY=1` ဖြင့် ပထမ အဆင့်နှစ်ခုကို skip လုပ်ပြီး SSH bootstrap တစ်ခုတည်းသာ လုပ်သည်။

### Daemon process နှင့် Security

- Socket directory ကို normalize ပြီးနောက် owner နှင့် `0700` permission များကို စစ်ဆေးပြီး၊ socket မိတ်ဆိနွေး `0600` ဖြစ်သည်။
- ပထမ packet မတိုင်မီ `SO_PEERCRED` (Linux) / `getpeereid` (macOS) မှတဆင့် သီလထက် UID ဖြစ်သော client များကို ခြေတံလှမ်းထားသည်။
- Daemon process သည် command line `--sock` နှင့် ၎င်း၏ path တိတိကျကျ ကိုက်ညီပြီး၊ peer က ထွက်ခွာပြီး သို့မဟုတ် မတုံ့ပြန်သော stale socket များကိုသာ take over လုပ်သည်။
- Linux တွင် `pidfd_open` + `pidfd_send_signal` သုံးပြီး၊ အခြား Unix များတွင် background မှ identity ကို ပြန်လည် စစ်ဆေးကာ PID reuse မှတဆင့် ဖြစ်သော TOCTOU ကို ဖြေရှင်းသည်။
- PTY input၊ exec stdin (Unix) နှင့် daemon process output queue များအားလုံးတွင် 4 MiB backpressure limit ထားရှိပြီး၊ blocking သို့မဟုတ် စနစ်လုံးစုံ ကြီးကြောင်း မဖြစ်စေရန် ကြိုတင် ချက်ချင်း ထားရှိသည်။

## ဖြစ်ဆောင်မှု စစ်ဆေးမှု အသေးစိတ်

${ ./bench/detail.md }
