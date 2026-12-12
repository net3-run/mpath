# သေချာမှန်ကန်သော ကွန်ရက်နှင့် NAT စမ်းသပ်ကိရိယာ

`mpath-sim` သည် မလ်တီပါသ် ပရိုတို့ကောများကို မှတ်ဉာဏ်အတွင်းသာ လည်ပတ်စေသည်။ စိတ်ကူးယဉ်နာရီက ဖြစ်ရပ်ခွဲများကို တိုးတက်စေပြီး၊ အခြေအနေ ၉ မျိုးရှိသော NAT ဂိတ်ဝက မက်ပင်းနှင့် ဖြတ်တောက်မှုများကို ဆုံးဖြတ်ပေးသည်။ ချိတ်ဆက်မှုများတွင် သတ်မှတ်ထားသည့်အတိုင်း နှောင့်နှေးမှု၊ ပါကက်ဆုံးရှုံးမှုနှင့် အလျင်ကန့်သတ်မှုများကို ဖြစ်ပေါ်စေသည်။ ကုဒ်တစ်ခုတည်းဖြင့် မိနစ်အတွင်းဆောင်ရွက်ရမည့် WAN အခြေအနေများကို မီလီစက္ကန့်အတွင်း ပြန်လည်တွက်ချက်နိုင်သော ရလဒ်များဖြင့် အပြီးသတ်နိုင်သည်။

၎င်းသည် တကယ့်ကွန်ရက်ကတ်နှင့် မချိတ်ဆက်ဘဲ၊ asynchronous runtime များအပေါ်လည်း မမှီခိုပေ။ `SimWorld` မှတစ်ဆင့် နိုဒ်များ၊ socket များ၊ ချိတ်ဆက်မှုများနှင့် hole-punching host များကို ဖော်ပြပေးထားသဖြင့် unit test များနှင့် regression test များက တိုက်ရိုက်မောင်းနှင်နိုင်သည်။

## အသုံးပြုပုံနှင့် interface များ

```rust
//! သေချာမှန်ကန်သော စိတ်ကူးယဉ်ကွန်ရက်တစ်ခုတွင် handshake ပြီးဆုံးပြီး stream တစ်ခုကို ပို့ဆောင်ပုံကို ပြသသည်။

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // သတ်မှတ်ထားသော seed ကြောင့် ပါကက်ဆုံးရှုံးမှု၊ jitter နှင့် အချိန်ဇယားတို့ကို ပြန်လည်တွက်ချက်နိုင်သည်။
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // စိတ်ကူးယဉ် socket ကို bind ပြီး server ၏ public IP ကို ရယူသည်။
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // နှစ်ဖက်စလုံး handshake ပြီးဆုံးသည်အထိ စိတ်ကူးယဉ်အချိန်ကို 2 ms တစ်ခါ တိုးတက်စေသည်။
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // stream တစ်ခုကို ပို့ပြီး တစ်ဖက်တွင် ဖတ်ရယူကာ FIN ဖြင့် အဆုံးသတ်သည်။
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("စိတ်ကူးယဉ်အချိန် {:?} တွင် {} ဘိုက် ရရှိခဲ့သည်", world.elapsed(), got.len());
  Ok(())
}
```

ကုဒ်အပြည့်အစုံကို [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) တွင် တွေ့နိုင်သည်။

### `SimWorld`

`SimWorld::new(seed)` သည် ပုံတူကူးယူနိုင်သော world handle ကို ဖန်တီးပေးပြီး၊ တူညီသော seed နှင့် လုပ်ဆောင်မှုအစဉ်ဖြင့် တူညီသော ရလဒ်များကို ရရှိနိုင်သည်။

- `add_node` / `add_node_with_nat`：နိုဒ်နှင့် NAT အပြုအမူများကို ထည့်သွင်းပြီး နိုဒ် ID ကို ပြန်ပေးသည်။
- `bind_socket` / `bind_socket_with_mtu`：နိုဒ်တစ်ခုပေါ်တွင် စိတ်ကူးယဉ် UDP သို့မဟုတ် TCP socket ကို bind ပြုလုပ်သည်။
- `node_pub_addr`：NAT မက်ပင်းမှတစ်ဆင့် နိုဒ်၏ public IP ကို ရယူသည်။
- `set_node_profile` / `set_socket_profile`：ချိတ်ဆက်မှုဆိုင်ရာ parameter များကို အစားထိုးသည်။
- `set_blackout` / `set_socket_blackout`：ချိတ်ဆက်မှုပြတ်တောက်မှုကို စမ်းသပ်ဖော်ပြသည်။
- `rebind_nat`：နိုဒ်၏ public IP ကို ပြောင်းလဲပြီး roaming အခြေအနေများကို ပြန်လည်ဖန်တီးသည်။
- `node_stat`：စုစည်းထားသော ပို့/ရယူမှု၊ ပါကက်ဆုံးရှုံးမှုနှင့် ECN ဂဏန်းများကို ဖတ်ရယူသည်။
- `now` / `elapsed` / `advance_by` / `step`：စိတ်ကူးယဉ်အချိန်ကို တိုးတက်စေသည်။
- `enable_pcap` / `take_pcap`၊ `enable_trace` / `take_trace`：packet capture နှင့် packet တစ်ခုချင်း၏ header trace ကို ရယူသည်။

### `LinkProfile`

တစ်ဖက်သတ်ချိတ်ဆက်မှုတစ်ခု၏ ရုပ်ပိုင်းဆိုင်ရာနှင့် လုပ်ငန်းဆောင်ရွက်သူဆိုင်ရာ လက္ခဏာများကို ဖော်ပြပြီး၊ default တန်ဖိုးမှာ 20 ms သန့်စင်သော ချိတ်ဆက်မှုတစ်ခုဖြစ်သည်—

- `prop_delay`၊ `jitter`：ပျံ့နှံ့မှုနှောင့်နှေးမှုနှင့် တစ်သမတ်တည်း jitter။
- `bw_bps`၊ `queue_byte_cap`：DropTail bottleneck bandwidth နှင့် queue အမြင့်ဆုံးပမာဏ။
- `policer_bps`၊ `policer_burst_byte`၊ `policer_peak_bps`၊ `policer_peak_burst_byte`၊ `policer_ecn`：single-rate သို့မဟုတ် dual-rate token bucket၊ ပါကက်ကို ဖျက်ဆီးနိုင်သည် သို့မဟုတ် ECN mark ထိုးနိုင်သည်။
- `loss_ppm`၊ `ge_enter_ppm`၊ `ge_stay_ppm`：လွတ်လပ်သော ပါကက်ဆုံးရှုံးမှုနှင့် Gilbert-Elliott burst packet loss။
- `reorder_ppm`၊ `reorder_delay`၊ `heavy_tail_ppm`၊ `heavy_tail_delay`：အစဉ်မှားယွင်းမှုနှင့် heavy-tail latency spike များ။
- `ack_compress_span`：အသေးစား ACK များကို ပေါင်းစည်းသည်။
- `blackout`၊ `block_udp`၊ `mtu`：ချိတ်ဆက်မှုပြတ်တောက်မှု၊ UDP ကိုသာ တားဆီးမှုနှင့် path MTU black hole။
- `codel_target`၊ `codel_interval`၊ `codel_ecn`：CoDel လုပ်ဆောင်သော queue management။
- `tcp_rto`：သေချာမှန်ကန်သော TCP payload ပါကက်ဆုံးရှုံးပြီးနောက် ထပ်မံပို့ဆောင်ရန် စောင့်ဆိုင်းမည့်အချိန်။

`SimLinkStat` သည် ဖြတ်သန်းမှုတစ်ဖက်စီ၏ ပို့/ရယူသော ဘိုက်/packet အရေအတွက်များ၊ ထို့ပြင် random၊ queue၊ token bucket၊ NAT၊ MTU၊ CoDel နှင့် black hole ကြောင့် ဖစ်ပေါ်သော ပါကက်ဆုံးရှုံးမှုအကြောင်းရင်းများ၊ ECN mark များနှင့် TCP ထပ်မံပို့ဆောင်မှုအရေအတွက်တို့ကို စုစည်းထားသည်။

### `SimNat`

`SimNat` သည် `NatType` အလိုက် routing ပြုလုပ်သော တကယ့် stateful gateway ဖြစ်သည်။ cone NAT အတွက် endpoint မှလွတ်သော mapping များကို ထိန်းသိမ်းပြီး၊ symmetric NAT အတွက် destination tuple အလိုက် port များကို ခွဲဝေပေးသည်။ ထို့ပြင် endpoint-agnostic၊ address-related နှင့် port-related inbound filtering များကို သီးခြားအသီးသီး အကောင်အထည်ဖော်ထားသည်။ `with_port_range` ဖြင့် mapping port space ကို ကျဉ်းမြောင်းစေ သို့မဟုတ် ချဲ့ထွင်နိုင်ပြီး၊ hard-symmetric အခြေအနေများကို ဖန်တီးရန် အသုံးပြုနိုင်သည်။

### Session မောင်းနှင်ခြင်း

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`：session တစ်စုံ၏ ပို့/ရယူမှုနှင့် timer များကို တိုးတက်စေသည်။
- `drive_flow_li(world, flow_li, step)`：bottleneck node တစ်ခုကို အများဆုံးအသုံးပြုနေသော `SimFlow` အစုများစွာကို တစ်ပြိုင်နက် တိုးတက်စေသည်။
- `run_pair(world, future_a, future_b, max_sim_dur)`：စိတ်ကူးယဉ်အချိန်အတွင်း future နှစ်ခုကို တစ်ပြိုင်နက် polling ပြုလုပ်ပြီး၊ hole-punching ကဲ့သို့သော asynchronous လုပ်ငန်းစဉ်များအတွက် သင့်လျော်သည်။

### Hole-punching နှင့် relay

`world.host(node_id)` သည် `SimPunchHost` ကို ပြန်ပေးပြီး၊ `mpath_punch::PunchHost` ကို အကောင်အထည်ဖော်ထားသဖြင့် တကယ့် hole-punching policy များကို စမ်းသပ်နိုဒ်ပေါ်တွင် လည်ပတ်နိုင်သည်။ `SimControlPair::new(world, ep_a, ep_b, one_way)` သည် ပျံ့နှံ့မှုနှောင့်နှေးမှုပါရှိသော control channel တစ်စုံကို ဖန်တီးပြီး၊ `ControlChannel` နှင့် `PunchSignal` နှစ်ခုစလုံးကို အကောင်အထည်ဖော်ပေးသည်။

`RelayLink::new(inner, relay_addr, peer_addr, channel)` သည် မည်သည့်ချိတ်ဆက်မှုပေါ်တွင်မဆို 4 ဘိုက် `ChannelData` header ကို ထည့်သွင်းပြီး၊ channel အလိုက် relay traffic ကို multiple ပြုလုပ်သည်။ `RelayQueue::push_drop_oldest` နှင့် `PushOutcome` တို့က bounded queue နှင့် discard policy ကို ပံ့ပိုးပေးပြီး၊ `ChannelDataHdr` က header encoding နှင့် decoding ကို တာဝန်ယူသည်။

### Packet capture နှင့် trace

`PcapWriter` သည် Wireshark ဖြင့် စစ်ဆေးနိုင်ရန် libpcap ပုံစံဖြင့် ရေးသားနိုင်သည်။ `SimPacketTrace` သည် ပို့ဆောင်ခဲ့သော packet တစ်ခုချင်း၏ နိုဒ်၊ packet အမျိုးအစား၊ sequence number နှင့် အလျားတို့ကို မှတ်တမ်းတင်ပြီး၊ assertion overhead နှင့် FEC အချိုးအစားများကို စစ်ဆေးရန် အသုံးပြုနိုင်သည်။

### ဆက်စပ် crate များ

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：စမ်းသပ်ရမည့် sans-I/O ဆွေးနွေးပွဲ။
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：ချိတ်ဆက်မှုနှင့် ဘာဗာ အခြေခံသဘောတရားများ။
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT အမျိုးအစား သတ်မှတ်ချက်များ။
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：စမ်းသပ်မှု အိမ်ရှင်ပေါ်တွင် ချိုင့်ဝှမ်းဖောက် မူဝါဒများကို လည်ပတ်ခြင်း။
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：တစ်ခုတည်းသော ဆွေးနွေးပွဲကို အစစ်အမှန် runtime ပေါ်တွင် အကောင်အထည်ဖော်ခြင်း။
