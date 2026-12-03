# ရင်းမြစ်စုံသုံး DoH recursive resolution

`mpath-doh` သည် [hio](https://atomgit.com/net3/hio) ၏ single-core completion-based async runtime အပေါ်အခြေခံ၍ RFC 8484 DoH resolver ကို အကောင်အထည်ဖော်ထားသည်။ စတင်ချိန်မှာပင် တရုတ်ပြည်တွင်း (Alibaba၊ Tencent၊ 360) နှင့် နိုင်ငံတကာ (Cloudflare၊ Google၊ Quad9) encrypted node များ၏ bootstrap IP များကို built-in ထည့်သွင်းထားသောကြောင့် plaintext DNS မလိုအပ်ဘဲ concurrent race ဖြင့် resolve လုပ်နိုင်သည်။

အတွင်းပိုင်းတွင် adaptive hedging scheduling၊ TTL ဖြင့် ကန့်သတ်ထားသော cache နှင့် poisoning filtering တို့ကို အသုံးပြု၍ availability နှင့် latency ကို အာမခံပေးပြီး pipeline တစ်လျှောက်လုံးတွင် `Arc`၊ lock သို့မဟုတ် atomic operation များကို လုံးဝအသုံးမပြုပါ။

## အသုံးပြုမှုနှင့် interface

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // ရင်းမြစ်စုံ racing resolver ကို တည်ဆောက်ပြီး တရုတ်ပြည်တွင်းနှင့် နိုင်ငံတကာ DoH node များ၏ static IP များကို built-in ထည့်သွင်းထားသည်
    let resolver = DohResolver::new(DohCfg::default());
    // AAAA နှင့် A record များကို concurrent resolve လုပ်ပြီး poisoning ဖြစ်သော သို့မဟုတ် public မဟုတ်သော address များကို အလိုအလျောက် filter လုပ်သည်
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Resolver တည်ဆောက်ခြင်း

`DohResolver::new` သည် `DohCfg` အပေါ်အခြေခံ၍ thread-local resolver ကို ဖန်တီးသည်။ upstream တစ်ခုချင်းစီတွင် သီးသန့် bootstrap IP whitelist ကို ချည်နှောင်ထားပြီး default အနေဖြင့် တရုတ်ပြည်တွင်း node များကို ဦးစားပေးကာ operator အမျိုးမျိုး group ခွဲ၍ shuffle လုပ်ထားသည်။

### Resolve လုပ်သည့် method များ

`resolve_a`၊ `resolve_aaaa`၊ `resolve_txt` နှင့် `resolve_dual` တို့အားလုံးသည် concurrent hedging ပုံစံဖြင့် race လုပ်ကြသည်။ `NxDomain` ကြုံတွေ့သောအခါ authoritative negative response ၏ semantic ကို ထိန်းသိမ်းထားပြီး `resolve_dual` သည် AAAA နှင့် A query များကို တပြိုင်နက် ထုတ်ပေးကာ dual-stack ၏ ပထမဆုံး packet ဖြင့် connection တည်ဆောက်သည့် latency ကို လျှော့ချပေးသည်။

### Response filter လုပ်ခြင်း

`is_sane_dns_ip` သည် response address သည် globally routable public range အတွင်းရှိမရှိ စစ်ဆေးပြီး private network range၊ CGNAT (`100.64.0.0/10`)၊ Fake-IP၊ Teredo နှင့် အသုံးများသော DNS poisoning blackhole IP များကို တားဆီးသည်။
