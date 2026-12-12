# NAT အပြုအမူအမျိုးအစားခွဲခြားမှုနှင့် STUN ကုဒ်ပြောင်း/ကုဒ်ဖြေခြင်း

`mpath-nat` သည် I/O မလိုအပ်သော NAT ဆုံးဖြတ်ချက်ပေးသည့် လိုင်ဘရာရီဖြစ်သည်။ STUN စူးစမ်းမှုမှ ရရှိသော မြေပုံချထားသည့် လိပ်စာများကို NAT အပြုအမူ ၉ မျိုးအဖြစ် စနစ်တကျစုစည်းပြီး၊ ပို့တ်အကွာအဝေးအပေါ် အခြေခံ၍ ဆင်မက်ထရစ် NAT ၏ ပို့တ်ကို ကြိုတင်ခန့်မှန်းနိုင်ခြင်းနှင့် တိုက်ရိုက် port hole ထွင်းနိုင်ခြင်းတို့ကို ဆုံးဖြတ်သည်။

ထို crate တွင် RFC 5389 STUN binding message များ၏ ကုဒ်ပြောင်း/ကုဒ်ဖြေခြင်း၊ NAT-PMP နှင့် PCP ပို့တ်မြေပုံချမှု message များကို ဖတ်ဖြေခြင်း၊ ထို့အပြင် တစ်ပြိုင်နက် စူးစမ်းမှုများတွင် ပြန်လည်အသုံးပြုနိုင်သည့် EWMA နှင့် hedge latency တွက်ချက်မှုများလည်း ပါဝင်သည်။

## အသုံးပြုနည်းနှင့် interface များ

```rust
//! STUN binding message များ၏ ကုဒ်ပြောင်း/ကုဒ်ဖြေခြင်းနှင့် NAT အပြုအမူအမျိုးအစားခွဲခြားမှုကို ပြသခြင်း။

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // Request ကို encode ပြီး ပြန်ဖတ်ကာ FINGERPRINT နှင့် ဖီးလ်များ ကိုက်ညီမှုကို စစ်ဆေးခြင်း
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // မြေပုံချထားသည့် လိပ်စာပါဝင်သော response ကို ဖန်တီးပြီး decode ခြင်း
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // လေ့လာတွေ့ရှိချက်များဖြင့် NAT အပြုအမူကို ဆုံးဖြတ်ခြင်း—မြေပုံချထားသည့် လိပ်စာမပြောင်းလဲဘဲ IP/ပို့တ်ပြောင်းလဲသည့် response မရရှိခြင်း
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

ကုဒ်အပြည့်အစုံကို [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) တွင် တွေ့နိုင်သည်။

### `NatType`

RFC 5780 နှင့် ကြိုတင်ခန့်မှန်းနိုင်သော step size ပါသည့် ဆင်မက်ထရစ် NAT တို့နှင့် ကိုက်ညီသည့် value ၉ မျိုးပါသော enum:

- `OpenInternet`—ကိုယ်ပိုင် public IP လိပ်စာနှင့် မြေပုံချထားသည့် လိပ်စာတို့ တူညီခြင်း။
- `NoPat`—public IP ဖြစ်သော်လည်း ပို့တ်ကို 1:1 ပြန်လည်ရေးသားထားခြင်း။
- `FullCone`၊ `Restricted`၊ `PortRestricted`—endpoint မှ မမှီခိုသော cone NAT များဖြစ်ပြီး၊ ၎င်းတို့၏ ကွာခြားချက်မှာ inbound filtering အခြေအနေများဖြစ်သည်။
- `Symmetric`—မြေပုံချထားသည့် ပို့တ်သည် ရည်ရွယ်သည့်လိပ်စာနှင့်အတူ ပြောင်းလဲပြီး၊ အကွာအဝေးကို ကြိုတင်ခန့်မှန်း၍မရခြင်း။
- `SymUdpFirewall`—ထွက်ခွာမှုမှတ်တမ်းရှိပြီးဖြစ်သော ရည်ရွယ်သည့်လိပ်စာများကိုသာ ခွင့်ပြုပြီး၊ မြေပုံချထားသည့် လိပ်စာကိုယ်တိုင်မှာ ရည်ရွယ်သည့်လိပ်စာနှင့်အတူ မပြောင်းလဲခြင်း။
- `SymmetricEasyInc`၊ `SymmetricEasyDec`—ပို့တ်သည် သတ်မှတ်ထားသော အပေါင်း/အနုတ် step size ဖြင့် တိုးလာသဖြင့် ကြိုတင်ခန့်မှန်းနိုင်ပြီး port spraying တွင် အသုံးပြုနိုင်ခြင်း။

ဆုံးဖြတ်ချက်အထောက်အကူ functions—`is_open`၊ `is_cone`၊ `is_easy_sym`၊ `is_symmetric`။ serialization အတွက် `as_u8` / `from_u8` ကို အသုံးပြုပြီး `Encode` / `Decode` ကို အကောင်အထည်ဖော်ထားသည်။

### `NatClassifier`

`NatProbeInput` သည် တစ်ကြိမ်စူးစမ်းမှုမှ ရရှိသော မူလလေ့လာတွေ့ရှိချက်အားလုံးကို လက်ခံသည်—

- `local_addr`—ကိုယ်ပိုင် binding လိပ်စာ။
- `mapped_primary`—အဓိက STUN endpoint မှ အစီရင်ထားသော external လိပ်စာ။
- `mapped_other`—ကိုယ်ပိုင် socket တစ်ခုတည်းမှ ဒုတိယ STUN endpoint ကို တောင်းဆိုရာတွင် ရရှိသော မြေပုံချထားသည့် လိပ်စာ။
- `mapped_stun_li`—စုံစမ်းမှုအစဉ်လိုက် မှတ်တမ်းတင်ထားသော သီးခြား STUN မြေပုံချထားသည့် လိပ်စာများစွာ။
- `recv_change_ip_port`၊ `recv_change_port`—RFC 5780 အရ IP ပြောင်းလဲခြင်း/ပို့တ်ပြောင်းလဲခြင်း ပြန်လာသော packet များ ရောက်ရှိခဲ့ခြင်း ရှိ/မရှိ။
- `port_sample_li`—အစဉ်လိုက် binding များမှ ရရှိသော မြေပုံချထားသည့် ပို့တ်များဖြစ်ပြီး၊ step size ကို ခန့်မှန်းရန် အသုံးပြုသည်။

`NatClassifier::classify(&input)` သည် `NatReport { nat, mapped, stride }` ကို ပြန်ပေးသည်။ `stride` သည် ခန့်မှန်းရရှိသော ပို့တ် step size ဖြစ်ပြီး၊ ခန့်မှန်း၍မရပါက 0 ဖြစ်သည်။

### STUN message များ

`StunReq` သည် Binding Request ကို ကိုယ်စားပြုပြီး၊ ဖီးလ်များမှာ 12 ဘိုက် `tx_id`၊ `change_ip`၊ `change_port` နှင့် `add_fingerprint` တို့ဖြစ်သည်။ `encode_to(&mut buf)` သည် message ထဲသို့ ရေးသွင်းပြီး အလျားကို ပြန်ပေးသည်။ `decode_from(pkt)` သည် magic cookie နှင့် FINGERPRINT ကို စစ်ဆေးသည်။ `StunResp` တွင် `mapped` နှင့် `other` ဟူသော ရွေးချယ်နိုင်သည့် endpoint နှစ်ခု ပါဝင်ပြီး၊ ကုဒ်ပြောင်း/ကုဒ်ဖြေ interface များမှာလည်း အတူတူဖြစ်သည်။

### ပို့တ်မြေပုံချမှု

- `MapRequest` + `MapProtocol`—`encode_natpmp` သည် NAT-PMP request ကို ဖန်တီးပြီး၊ `encode_pcp` သည် PCP request ကို ဖန်တီးသည်။
- `decode_natpmp_map` / `decode_pcp_map`—response များကို ဖတ်ဖြေပြီး `MapLease` သို့မဟုတ် `PcpMapResponse` ကို ရရှိသည်။
- `renew_after_sec`—lease ကာလအပေါ် အခြေခံ၍ lease ပြန်လည်တိုးမြှင့်ရမည့် အချိန်ကို ပြန်ပေးသည်။

### latency ခန့်မှန်းခြင်း

`EwmaRtt` သည် `record_ok(rtt_us)` ဖြင့် အောင်မြင်သော sample များကို ပေါင်းစည်းသည် (alpha = 1/4)။ `record_fail(now_ns)` သည် exponential backoff ဖြင့် cooldown အတွင်းသို့ ဝင်သွားစေပြီး၊ `in_cooldown` သည် ယခုလည်း cooldown အတွင်း ရှိနေသေးသလားကို စစ်ဆေးသည်။

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` သည် RTT ၏ p75 ကို 1.5 ဖြင့် မြှောက်ပြီး သတ်မှတ်ထားသော interval အတွင်း ညှိထားသည်။ ၎င်းကို တစ်ပြိုင်နက် တောင်းဆိုမှုများအတွက် hedge latency အဖြစ် အသုံးပြုသည်။ sample မရှိပါက `fallback` ကို ပြန်ပေးသည်။

### ဆက်စပ် crate များ

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)—binary read/write နှင့် `Encode` / `Decode`။
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)—အမျိုးအစားခွဲခြားမှုရလဒ်များကို အသုံးပြု၍ port hole ထွင်းရေးနည်းဗျူဟာ ရွေးချယ်ခြင်း။
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)—NAT gateway ၏ အခြေအနေ ၉ မျိုးကို simulate ပြုလုပ်ခြင်း။
