# hio အပေါ် အခြေခံထားသော မလ်တီပါသ် ပို့ဆောင်မှု အဒက်တာအလွှာ

`mpath-hio` သည် sans-I/O ၏ [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) ဆက်သွယ်မှုကို [hio](https://atomgit.com/net3/hio) runtime သို့ ချိတ်ဆက်ပေးသည်။

reactor task တစ်ခုသည် ဆက်သွယ်မှုအခြေအနေကို ထိန်းသိမ်းထားပြီး၊ send/receive task အများအပြားက အောက်ခံလင့်ခ်များကို လည်ပတ်စေသည်။ thread များကျော် ခေါ်ဆိုသူများသည် အကန့်အသတ်ရှိသော fragment handle များမှတစ်ဆင့် reactor နှင့် ဆက်သွယ်ကြသည်။ ဤ crate သည် အဒက်တာအဖြစ်သာ တာဝန်ယူသည်—zero-copy page pool၊ UDP/TCP carrier၊ shared port multiplexing နှင့် hole-punching host တို့ကို ဆောင်ရွက်ပြီး hio ၏ runtime နှင့် scheduling ကို ပြန်လည်အကောင်အထည်ဖော်ခြင်း မရှိပေ။

## စွမ်းဆောင်ရည် နှိုင်းယှဉ်ချက်

${ ./bench/overview.md }

## အသုံးပြုပုံနှင့် interface များ

```rust
//! hio runtime ပေါ်တွင် dual-link UDP မလ်တီပါသ် ဆက်သွယ်မှုတစ်ခု တည်ဆောက်ပြီး stream တစ်ခုကို ပို့ဆောင်ပုံ နမူနာပြခြင်း။

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // server သည် port 0 ပေါ်တွင် UDP လင့်ခ်နှစ်ခုကို bind လုပ်ထားပြီး accept ပြုလုပ်ပြီးနောက်မှသာ port ကို တကယ် သုံးစွဲမည်။
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // client သည် တူညီသော address တွင် လင့်ခ်နှစ်ခုကို bind လုပ်ပြီး server ၏ တကယ့် address ဖြင့် အချိုးညီသော လမ်းကြောင်းနှစ်ခုကို တည်ဆောက်သည်။
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // စီစဉ်ထားသော high-speed stream တစ်ခုကို ဖွင့်ပြီး ပို့ဆောင်ပြီးနောက် FIN ဖြင့် write direction ကို ချက်ချင်း ပိတ်သည်။
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("ဘိုက် {} ဘိုက် ရရှိခဲ့သည်", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

ကုဒ်အပြည့်အစုံကို [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) တွင် တွေ့နိုင်သည်။

### `SlabPage` နှင့် `LocalSlabPool`

`SlabPage` သည် thread-local arena မှ ပြန်လည်အသုံးပြုနိုင်သော page ဖြစ်ပြီး `SLAB_CAP` သည် 2 KiB ဖြစ်သည်။ ၎င်းသည် `mpath_link::OwnedBuf` ကို အကောင်အထည်ဖော်ထားပြီး header cursor ဖြင့် ကြိုတင်သတ်မှတ်ထားသော space ကို မှတ်တမ်းတင်သည်—

- `clear` / `copy_from` / `try_copy_from`：memory တစ်ခုတည်းကို ပြန်လည်အသုံးပြု၍ contents ကို ရေးသားသည်။
- `reserve_head` / `advance` / `unadvance`：လင့်ခ်ပေါ်တွင် in-place အနေဖြင့် header ထည့်ခြင်း၊ ဖယ်ရှားခြင်းတို့ကို ပြုလုပ်ပြီး payload ကို ရွှေ့ပြောင်းခြင်း မရှိပေ။
- `prepare_for_rx` / `prepare_len`：receive မပြုလုပ်မီ length နှင့် writable range ကို စီစဉ်သည်။

`LocalSlabPool::new(prealloc)` သည် arena ကို ကြိုတင် allocate လုပ်သည်။ `take` သည် default page ကို ရယူပြီး `take_for(cap)` သည် `cap` ကို ထည့်သွင်းနိုင်သော အသေးဆုံး page ကို ရယူသည်။ `SlabPage` သည် `Drop` ဖြင့် pool သို့ ချက်ချင်း ပြန်အမ်းပြီး `trim_idle_rss` သည် idle အချိန်တွင် physical page များကို system သို့ ပြန်အမ်းပေးသည်။

### UDP နှင့် TCP carrier များ

`HioUdpLink` သည် fine-tune ပြုလုပ်ထားသော UDP socket တစ်ခုကို wrap လုပ်ပြီး `AsyncLink<SlabPage>` ကို အကောင်အထည်ဖော်သည်—

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`：socket တစ်ခုတည်း သို့မဟုတ် အစဉ်လိုက် port pool။
- `bind_reuse_port`：multi-core worker များအတွက် port တစ်ခုတည်းကို shared သုံးစွဲစေပြီး kernel က stream အလိုက် distribute ပေးသည်။
- တည်ဆောက်ချိန်တွင် GSO နှင့် Linux `UDP_GRO` ကို စစ်ဆေးသည်။ `with_mtu` သည် ကြေညာထားသော path MTU ကို overwrite ပြုလုပ်နိုင်သည်။
- `set_ttl` သည် IPv4 TTL သို့မဟုတ် IPv6 hop count ကို သတ်မှတ်ပြီး `set_ecn` သည် egress ECN marking ကို ပြောင်းလဲသည်။

`TcpLink` သည် `[u16_be length | payload]` ဖြင့် frame ခွဲထားသော reliable stream ကို ပံ့ပိုးပေးပြီး `LinkCaps::RELIABLE_STREAM` ကို ကြေညာသည်။ 2-byte reserved header နှင့် zero-copy `BytesMut` adapt buffer များဖြင့် frame-based send/receive ကို ပံ့ပိုးသည် (ထို့အပြင် `recv_frame_bytes_mut` သည် ထိန်းချုပ်နိုင်သော `BytesMut` frame ကို တိုက်ရိုက် ဖြတ်ထုတ်ပေးနိုင်သည်)။ `connect` သည် လင့်ခ်ကို တည်ဆောက်ပြီး `connect_reuse` နှင့် `sim_open_reuse` တို့သည် TCP simultaneous open ကို ပံ့ပိုးသည်။ `TcpListener::bind` နှင့် `accept` တို့သည် connection များကို လက်ခံသည်။ `TcpError` နှင့် `TcpResult` တို့သည် error များကို စုစည်းထားသည်။

### `HioMpConn` နှင့် `HioMpListener`

`HioMpConn` သည် single-session connection handle ဖြစ်ပြီး အောက်ခံ reactor သည် ပိတ်ခြင်းမခံရမီအထိ ဆက်လက်လည်ပတ်နေမည်—

- `connect(link_li, peer_addr_li, cfg)`：client ဘက်မှ ချိတ်ဆက်ပြီး လမ်းကြောင်းများကို `(link, peer_addr)` အတွဲအဖြစ် တည်ဆောက်သည်။
- `listen(link_li, cfg)`：server သည် bind လုပ်ထားပြီးသော လင့်ခ်များပေါ်တွင် ဆက်သွယ်မှုတစ်ခုကို တည်ဆောက်သည်။
- `from_punched(role, path_li, cfg)`：hole-punching မှ ရရှိသော `PunchedPath` ကို တိုက်ရိုက်အသုံးပြုပြီး local နှင့် remote တို့၏ တစ်ခုနှင့်တစ်ခု ကိုက်ညီမှုကို ထိန်းသိမ်းသည်။
- `handle()`：cross-core worker များအတွက် `&MpShardHandle` ကို ရယူသည်။
- `local_addr_li()`：အောက်ခံလင့်ခ်၏ bind address။
- `path_adder()` / `add_punched_path` / `add_punched_path_li`：လည်ပတ်နေသော ဆက်သွယ်မှုသို့ လမ်းကြောင်းများကို hot-add ပြုလုပ်သည်။
- `path_delivered_li()` / `path_rx_byte_li()`：လမ်းကြောင်းတစ်ခုစီအလိုက် acked / RX byte များကို စုစည်းတွက်ချက်သည်။
- `telemetry()`：telemetry ကို မပိုင်ဆိုင်သော read handle။
- `into_handle()`：handle ကို consume ပြုလုပ်ကာ `MpShardHandle` ကို ရယူ၍ thread များကျော် ရွှေ့ပြောင်းနိုင်သည်။

`HioMpListener::plan(addr, port_cnt, cfg)` သည် bind plan ကိုသာ မှတ်တမ်းတင်ပြီး `accept` အချိန်တွင် hio runtime အတွင်း port များကို bind လုပ်ကာ server-side `HioMpConn<HioUdpLink>` ကို ပြန်ပေးသည်။ `plan_addr_li` သည် သတ်မှတ်ထားသော address ကို ပြန်လည်အသုံးပြုနိုင်သည်။

### မျှဝေထားသော ဆက်သွယ်မှု handle `MpSessionHandle`

`HioMpConn` နှင့် `MuxSessionHandle` နှစ်ခုစလုံးသည် `Deref` မှတစ်ဆင့် `MpSessionHandle` ကို ပြန်လည်အသုံးပြုကြသဖြင့် stream၊ datagram၊ handshake နှင့် statistics method များကို တစ်ကြိမ်သာ အကောင်အထည်ဖော်ရန် လိုအပ်သည်—

- `open_stream` / `send` / `recv`：reliable stream။
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`：မရေမရာ datagram။
- `close`：သပ်ရပ်စွာ ပိတ်ခြင်း။
- `wait_established` / `is_established`：handshake ပြီးစီးမှုကို စောင့်ဆိုင်းခြင်း သို့မဟုတ် စစ်ဆေးမေးမြန်းခြင်း။
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：စာရင်းအင်းများနှင့် လမ်းကြောင်း snapshot များ။
- `handle()`：`MpShardHandle` ကို ရယူခြင်း။

### `MpShardHandle`

core များကြားရှိ coroutine များနှင့် reactor ကြားရှိ အကန့်အသတ်ပါ handle တစ်ခုဖြစ်ပြီး `send` / `recv` / `try_send` / `try_recv`၊ `open_stream`၊ `set_stream_class`၊ `switch_cc`၊ datagram ပို့ခြင်းနှင့် လက်ခံခြင်းအပြင် `close` ကိုလည်း ပံ့ပိုးသည်။ ၎င်းသည် `Rc<RefCell<_>>` session state ကို reactor thread အပြင်သို့ ယူဆောင်မသွားစေရန် ကာကွယ်ပေးသည်။

### `HioMpMux` နှင့် `MuxSessionHandle`

`HioMpMux` သည် ရှုပ်ထွေးစေထားသော session ID များအရ မျှဝေအသုံးပြုထားသော UDP port နှင့် TCP listener port တစ်ခုကို multiplex လုပ်သည်：

- `new(udp_li, tcp_listener_li)`：thread တစ်ခုတည်းသုံး multiplexer ကို စတင်ခြင်း။
- `register(key, cfg)`：`ObfsKey` ဖြင့် session ကို မှတ်ပုံတင်ပြီး `MuxSessionHandle` ကို ပြန်ပေးခြင်း။
- `attach_udp_link` / `attach_tcp_link`：roaming သို့မဟုတ် fallback carrier ကို ရှိပြီးသား session တစ်ခုနှင့် ချိတ်ဆက်ခြင်း။
- `unregister`၊ `has_session`၊ `session_cnt`၊ `udp_addr_li`၊ `udp_port_li`၊ `tcp_port_li`：စီမံခန့်ခွဲမှု plane ဆိုင်ရာ query များ။
- `send_punch`：မျှဝေအသုံးပြုထားသော UDP socket မှ ရှုပ်ထွေးစေထားသော hole-punching probe packet ကို ပို့ခြင်း။
- `dial_mux_tcp`：ဆန့်ကျင်ဘက်ရှိ မျှဝေအသုံးပြုထားသော TCP listener port သို့ ချိတ်ဆက်ခေါ်ဆိုပြီး authentication ကို ပြီးစီးစေခြင်း။

`MuxSessionHandle` သည် `HioMpMux` အတွင်း မှတ်ပုံတင်ထားသော session တစ်ခုတည်းအတွက် handle ဖြစ်သည်：

- `session_id()`：မှတ်ပုံတင်ထားသော session နံပါတ်။
- `path_cnt()`：multiplexer တွင် မှတ်ပုံတင်ထားသော လက်ရှိလမ်းကြောင်းအရေအတွက်။
- ကျန် stream၊ datagram၊ handshake နှင့် စာရင်းအင်းဆိုင်ရာ method များသည် `Deref` မှတစ်ဆင့် `MpSessionHandle` ကို ပြန်လည်အသုံးပြုသည်။

`mux_driver_cfg`၊ `mux_runtime_builder` နှင့် `tcp_rx_cap` တို့သည် server ဘက်အတွက် အကြံပြုထားသော configuration များကို ပေးသည်။

### Hole-punching host

`HioPunchHost` သည် [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) ၏ `PunchHost` ကို အကောင်အထည်ဖော်ပြီး UDP binding၊ port pool၊ TCP simultaneous open၊ sleep နှင့် clock တို့ကို ပံ့ပိုးပေးသဖြင့် hole-punching policy များကို အမှန်တကယ် socket များပေါ်တွင် တိုက်ရိုက် run လုပ်နိုင်သည်။

`ObfsPunchHost::new(key, dir_client)` သည် ၎င်းအပေါ် [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) ကို အလွှာတစ်ခုအဖြစ် ထပ်မံပေါင်းစပ်ပေးပြီး hole-punching policy အားလုံးကို ရှုပ်ထွေးစေထားသော link ပေါ်တွင် transparent ဖြစ်စွာ လုပ်ဆောင်စေသည်။ `new_aead256` သည် directional AES-256-GCM key ကို အသုံးပြုသည်။

### ဆက်စပ် crate များ

- [hio](https://atomgit.com/net3/hio)：အောက်ခံ completion-based asynchronous runtime နှင့် socket။
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：လမ်းကြောင်းအများ protocol state machine။
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：link abstraction နှင့် buffer trait။
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：obfuscation နှင့် AEAD wrapping။
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：hole-punching policy များနှင့် ညှိနှိုင်းဆောင်ရွက်မှု။

## စွမ်းဆောင်ရည်အကဲဖြတ်မှု အသေးစိတ်အချက်အလက်များ

${ ./bench/detail.md }
