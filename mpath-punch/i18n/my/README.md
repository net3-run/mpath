# runtime မှ မသက်ဆိုင်သော NAT ပေါက်ဖောက် ညှိနှိုင်းမှု

`mpath-punch` သည် NAT နောက်ပိုင်းတွင် လမ်းကြောင်းနှစ်ခုကို ဖွင့်ပေးရန် တာဝန်ရှိသည်။ နှစ်ဖက်၏ NAT အမျိုးအစားနှင့် candidate address များကို လဲလှယ်ပြီး တိုက်ရိုက်ချိတ်ဆက်မှု၊ cone၊ symmetric သို့မဟုတ် relay မူဝါဒကို ရွေးချယ်ကာ probe အောင်မြင်ပြီးနောက် session ကို တိုက်ရိုက်အသုံးပြုနိုင်သော link ကို ပေးပို့သည်။ UDP အသုံးမပြုနိုင်ပါက TCP simultaneous open အဖြစ် ပြောင်းအသုံးပြုနိုင်သည်။

crate ကိုယ်တိုင်သည် socket နှင့် clock ကို မထိတွေ့ဘဲ I/O အားလုံးကို `PunchHost` မှတစ်ဆင့်၊ signaling အားလုံးကို `PunchSignal` မှတစ်ဆင့် ထည့်သွင်းသည်။ ထို့ကြောင့် မူဝါဒအစုတစ်ခုတည်းကို တကယ့် `hio` runtime အဖြစ် [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) တွင်လည်းကောင်း၊ deterministic simulator [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) တွင်လည်းကောင်း လည်ပတ်နိုင်သည်။

## အသုံးပြုမှုနှင့် interface

```rust
//! နှစ်ဖက်၏ NAT အမျိုးအစားအလိုက် ပေါက်ဖောက်မူဝါဒကို ရွေးချယ်ပြီး ပေါက်ဖောက် probe packet များကို စစ်ဆေးပြသရန် နမူနာ။

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // Cone NAT သည် ကြိုတင်ခန့်မှန်းနိုင်သော symmetric NAT အတွက် symmetric ဘက်ရှိ port ကို ကြိုတင်ခန့်မှန်းသည်။
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Probe packet သည် 32 byte သတ်မှတ်ထားပြီး magic နှင့် CRC32 checksum ပါဝင်သည်။
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // တစ်ဖက်က ကိုယ်ပိုင် nonce ဖြင့် Pong ဖြေပေးသည်။
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

ကုဒ်အပြည့်အစုံကို [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) တွင် ပါဝင်သည်။

### မူဝါဒရွေးချယ်မှု

`select_punch_method(local, remote)` သည် နှစ်ဖက်၏ `NatType` ကို `UdpNatClass`（`Open`၊ `Cone`၊ `EasySym`၊ `HardSym`၊ `Unknown`）အဖြစ် ပေါင်းစပ်ပြီး decision table မှတစ်ဆင့် `PunchMethod` ကို ရယူသည်။

- `Direct`။ နှစ်ဖက်စလုံး public network တွင်ရှိသဖြင့် တိုက်ရိုက်ချိတ်ဆက်သည်။
- `Cone`။ တစ်ဖက်ဖြစ်စေ၊ နှစ်ဖက်စလုံးဖြစ်စေ open သို့မဟုတ် cone အမျိုးအစားဖြစ်သည်။
- `SymToCone`။ Cone နှင့် symmetric ပေါင်းစပ်မှု။
- `BothEasySym`။ နှစ်ဖက်စလုံးကြိုတင်ခန့်မှန်းနိုင်သော step ရှိသည့် symmetric NAT ဖြစ်သည်။
- `TcpSimOpen`။ UDP လမ်းကြောင်း အသုံးမပြုနိုင်သည့်အခါ caller က `TcpPuncher` ကို သီးသန့်ရွေးချယ်သည်။ decision table က ယင်းကို ပြန်မပေးပါ။
- `RelayOnly`။ တစ်ဖက်ဖြစ်စေ၊ နှစ်ဖက်စလုံးဖြစ်စေ unknown သို့မဟုတ် hard symmetric ဖြစ်သဖြင့် relay မှတစ်ဆင့်သာ သွားနိုင်သည်။

### `PunchProfile` နှင့် candidate address များ

`PunchProfile` တွင် `nat`၊ ကြိုတင်ခန့်မှန်း step `stride`၊ ပဋ္ဌိပက္ခဆုံးဖြတ်ရန်အတွက် `nonce` နှင့် အများဆုံး `MAX_CANDIDATE_CNT` ခုအထိ `Candidate` ပါဝင်သည်။ `Candidate` သည် `LinkAddr`၊ priority နှင့် reflection address ဖြစ်/မဖြစ်တို့ဖြင့် ဖွဲ့စည်းထားသည်။ `Encode` / `Decode` ကို implement လုပ်ထားသဖြင့် control message payload အဖြစ် တိုက်ရိုက်ထည့်သွင်းနိုင်သည်။

### `PunchPacket`

သတ်မှတ်ထားသော 32 byte probe packet တွင် magic နှင့် version နောက်တွင် `kind`（`Ping` / `Pong`）、`flag`၊ `session_token`၊ `sender_nonce`၊ `seq` တို့ အစဉ်လိုက်ပါဝင်ပြီး နောက်ဆုံး 4 byte သည် CRC32 ဖြစ်သည်။

- `ping(session_token, sender_nonce, seq)` သည် probe ကို ဖန်တီးသည်။
- `pong(local_nonce)` သည် ဖြေကြားမှုကို ဖန်တီးသည်။
- `encode_to(buf)` သည် buf ထဲသို့ ရေးသွင်းပြီး အလျားကို ပြန်ပေးသည်။
- `decode_verify(pkt)` သည် အလျား၊ magic၊ version နှင့် CRC32 ကို စစ်ဆေးသည်။

### `PunchCoordinator`

ပေါက်ဖောက်မှုတစ်ကြိမ်ကို ညှိနှိုင်းရာတွင် အပြည့်အစုံ လုပ်ငန်းစဉ်မှာ—

- `negotiate(signal, local, req_id)` သည် `PunchProfile` များကို လဲလှယ်ပြီး `nonce` ၏ အကြီးအငယ်အလိုက် `GlareRole` ကို ရယူကာ remote profile၊ ရွေးချယ်ထားသော method နှင့် role တို့ကို ပြန်ပေးသည်။
- `run_strategy(peer_key, role, ctx, strategy)` သည် backoff၊ blacklist နှင့် symmetric ပေါက်ဖောက် mutex များ၏ ကာကွယ်မှုအောက်တွင် မူဝါဒကို အကောင်အထည်ဖော်ပြီး `Vec<PunchedPath>` ကို ပြန်ပေးသည်။

`resolve_glare` သည် သတ်မှတ်နိုင်သော နည်းလမ်းဖြင့် တစ်ပြိုင်နက် ဆုံးဖြတ်ချက်ချခြင်းဖြစ်သည်။ `PunchBackoff` သည် အနိမ့်ကျမှုအကြိမ်ရေအလိုက် exponential backoff ပြုလုပ်ပြီး `PunchBlacklist` သည် ဆက်တိုက်အနိမ့်ကျပြီးနောက် တစ်ဖက်ကို ယာယီပိတ်ထားသည်။ `SymPunchLock` သည် တစ်ချိန်တည်းတွင် heavyweight symmetric ပေါက်ဖောက်တစ်ခုသာ လည်ပတ်နိုင်စေသည်။

### အတွင်းသုံး မူဝါဒများ

- `ConePuncher`။ candidate address များကို လဲလှယ်ပြီးနောက် နှစ်ဘက်သို့ probe ပို့သည်။ Cone NAT အတွက် သင့်လျော်သည်။
- `SymPuncher`။ `sym_to_cone()` သည် cone နှင့် symmetric ပေါင်းစပ်မှုအတွက်၊ `both_easy_sym()` သည် နှစ်ဖက်စလုံး ကြိုတင်ခန့်မှန်းနိုင်သော symmetric အတွက် အသုံးပြုသည်။ အတွင်းပိုင်းတွင် `PortSpray` ဖြင့် ကြိုတင်ခန့်မှန်းထားသော port အနီးတစ်ဝိုက်တွင် port များကို ပစ်လွှတ်သည်။
- `TcpPuncher`။ တစ်ခုတည်းသော local port ကို ပြန်အသုံးပြု၍ TCP simultaneous open ပြုလုပ်ပြီး connection ကို အတည်ပြုသည်။

၎င်းတို့အားလုံးသည် `PunchStrategy` ကို implement လုပ်ထားပြီး `method`၊ `signal_range`၊ `initiate` နှင့် `respond` တို့ကို ပံ့ပိုးပေးကာ `PunchCoordinator` မှ ခေါ်ဆိုအသုံးပြုသည်။

### `PunchHost` နှင့် `PunchSignal`

`PunchHost` သည် I/O နှင့် clock ကို abstract လုပ်ထားသည်။ buffer များကို allocate/reclaim လုပ်ခြင်း၊ UDP bind၊ port pool bind၊ TCP simultaneous open၊ sleep၊ လက်ရှိအချိန်၊ reflection address နှင့် TTL setting တို့ကို ထိန်းချုပ်သည်။ တကယ့် implementation များကို `mpath-hio` ရှိ `HioPunchHost` နှင့် `ObfsPunchHost` တွင် တွေ့နိုင်ပြီး simulation implementation ကို `SimPunchHost` တွင် တွေ့နိုင်သည်။

`PunchSignal` သည် `ControlMsg` များကို ပို့ခြင်းနှင့် လက်ခံခြင်းကိုသာ တောင်းဆိုသည်။ `CtlPunchSignal` သည် မည်သည့် `mpath_ctl::ControlChannel` ကိုမဆို signaling channel အဖြစ် adapter လုပ်နိုင်သည်။

### ဆက်စပ် crate များ

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)။ NAT အမျိုးအစားနှင့် step။
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl)။ control message များနှင့် signaling channel များ။
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)။ link နှင့် address abstract များ။
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：အစစ်ကဲ့သို့သော socket host။
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：သေချာသော host နှင့် NAT ပုံသဏ္ဍာန်။
