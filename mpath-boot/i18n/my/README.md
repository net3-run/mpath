# Dual-stack hole punching နှင့် multipath bootstrap

`mpath-boot` သည် multipath application များ၏ ချိတ်ဆက်မှုတည်ထောင်ခြင်းလုပ်ငန်းစဉ်ကို သီးသန့် bootstrap layer အဖြစ်ခွဲထုတ်ပေးပြီး STUN reflection၊ public network နှင့် overlay network/local network တို့အတွက် channel လေးခုဖြင့် concurrent hole punching၊ UDP racing၊ TCP simultaneous open နှင့် network ပြတ်တောက်သွားသောအခါ port ပြောင်း၍ roaming လုပ်ခြင်းတို့ကို [msync](https://atomgit.com/net3/mpath/tree/main/msync) နှင့် [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) တို့ မျှဝေအသုံးပြုနိုင်ရန် ပံ့ပိုးပေးသည်။

အောက်ခြေတွင် [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)၊ [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip)၊ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) နှင့် [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) တို့ကို အသုံးပြုသည်။

Client သည် RFC 8305 အတိုင်း concurrent fallback လုပ်ဆောင်ပြီး UDP hole punching စတင်၍ 200 ms အကြာတွင် TCP candidate အားလုံးကို တပြိုင်နက် dial လုပ်ကာ ပထမဆုံးအောင်မြင်သည့်အရာက အနိုင်ရသည်။ UDP ပိတ်ဆို့ခံရသောအခါ hole punching window တစ်ခုလုံးပြည့်အောင် စောင့်ဆိုင်းရန်မလိုတော့ပါ။ Candidate profile ကို ပြင်ဆင်ရာတွင် local interface များကို ဦးစွာ scan လုပ်ပြီး public သို့မဟုတ် ULA IPv6 မရှိပါက v6 STUN ကို ကျော်သွားသည်။

## အသုံးပြုမှုနှင့် interface များ

```rust
//! shared port view၊ dual-stack candidate profile နှင့် plaintext/obfuscated carrier များ တည်ဆောက်ပုံကို သရုပ်ပြသည်။

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // မျှဝေအသုံးပြုသည့် lane လေးခု UDP port များနှင့် TCP listening port ကို စုစည်းပေးသည်
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // peer မှမြင်နိုင်သော IP အတွက် hole-punching candidate profile ကို တည်ဆောက်ပြီး UDP/TCP address list များကို ထုတ်ယူသည်
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // နောက်ပိုင်း ချိတ်ဆက်မှုတည်ထောင်ခြင်းအတွက် ရွေးချယ်အသုံးပြုနိုင်သည့် zero-configuration plaintext သို့မဟုတ် obfuscated carrier
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### Transport carrier များ

- `PlainCarrier`: `HioLink` ၏ plaintext UDP/TCP transport ကို တိုက်ရိုက်အသုံးပြုသည်။
- `ObfsCarrier`: UDP/TCP subpath တစ်ခုချင်းစီတွင် `ObfsLink` ကို အသုံးချပြီး shared port demultiplexing နှင့် ကိုက်ညီစေသည်။
- `AeadCarrier`: Directional AES-256-GCM carrier ဖြစ်ပြီး key schedule နှစ်ခုစလုံးကို တစ်ကြိမ်သာ expand လုပ်ကာ `Rc` မှတဆင့် hole-punching socket အားလုံးသို့ မျှဝေပေးသည်။

### Port pool နှင့် candidate profile

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: Public network နှင့် overlay network တို့၏ v4/v6 concurrent channel များကို bind လုပ်ပြီး STUN reflection ကိုပါ ပြီးစီးစေသည်။
- `SharedBootPool`: Daemon ၏ STUN mapping များ၊ local network card view နှင့် listening port များကို cache လုပ်ထားပြီး `fetch_refresh` / `apply_refresh` သည် lock-free background incremental refresh ကို ပံ့ပိုးပေးသည်။
- Gateway port mapping: စတင်ချိန်တွင် default gateway ကို ချက်ချင်းစစ်ဆေးပြီး RFC 6886 NAT-PMP / RFC 6887 PCP အတိုင်း UDP/TCP lease များကို တောင်းခံကာ background တွင် lease ကာလအလိုက် သက်တမ်းတိုးပြီး destructor လုပ်ဆောင်ချိန်တွင် ပြန်လွှတ်ပေးသည်။ Request တစ်ခုချင်းစီတွင် timeout တိုပါသဖြင့် gateway မရှိခြင်း သို့မဟုတ် CI ပတ်ဝန်းကျင်ဖြစ်ခြင်းကြောင့် bootstrap ကို block လုပ်သွားမည်မဟုတ်ပါ။

### ချိတ်ဆက်မှုတည်ထောင်ခြင်း၊ multiplexing နှင့် roaming

- `boot_client_p2p` / `boot_server_p2p`: Session တစ်ခုတည်းအတွက် point-to-point dual-stack ချိတ်ဆက်မှုတည်ထောင်ခြင်းနှင့် background hole-punching hot convergence။
- `boot_mux_client` / `mux_daemon_spray`: Shared daemon port ပေါ်တွင် multi-session obfuscated ချိတ်ဆက်မှုတည်ထောင်ခြင်း၊ symmetric NAT collaborative spraying နှင့် TCP simultaneous open (`obfs_tcp_sim_open`)။
- `roam_obfs_udp`: Network ကူးပြောင်းပြီးနောက် UDP port အသစ်ဖြင့် probe လုပ်ပြီး ရှိပြီးသား multipath session ကို migrate လုပ်သည်။
