# hio ئاساسىدىكى كۆپ يوللۇق يۆتكىلىش ماسلىشىش قەۋىتى

`mpath-hio` sans-I/O بولغان [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) سېسسىيەسىنى [hio](https://atomgit.com/net3/hio) رەنتىمغا باغلايدۇ.

رېئاكتور ۋەزىپىسى سېسسىيە ھالىتىنى ساقلايدۇ؛ بىرقانە يەتكۈزۈش-قىلىش ۋەزىپىلىرى ئاستى قاتلاملىق يوللارنى سۇرۇپ يۈرىدۇ؛ خات ئارىلىقىدىكى چاقىرغۇچىلار چەكلىك بۆلەك ھىندىسى ئارقىلىق رېئاكتور بىلەن ئالاقىلىشىدۇ. بۇ crate پەقەت ماسلاشتۇرۇشنىلا قىلىدۇ: نۆل كۆچۈرۈش بېيت يىغىنچىسى، UDP/TCP تاشۇغۇچ، ئورتاق پورت كۆپ يۆنىلىشلىك ئىشلىتىش ۋە تېۋۇش ئىگىسى؛ hio نىڭ رەنتىم ۋە باشقۇرۇشىنى قايتا ئىجرا قىلمايدۇ.

## ئىقتىدار سېلىشتۇرمىسى

${ ./bench/overview.md }

## ئىشلىتىش ۋە ئارايۈز

```rust
//! hio رەنتىمىدا قوش يوللۇق UDP كۆپ يوللۇق سېسسىيە قۇرۇش ۋە بىر ئېقىم يۆتكىلىشنى كۆرسىتىدۇ.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // سېرۋېر 0 پورتتا ئىككى UDP يولى باغلايدۇ، accept دىن كېيىن ھالقىدا پورت ئىگىلەيدۇ
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // كلىيېنت ئوخشاش ئادرېستا ئىككى يول باغلايدۇ، سېرۋېرنىڭ ھەقىقىي ئادرېسى بىلەن سىممېترىك ئىككى يول قۇرىدۇ
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // بىر تەرتىپلىك يۇقىرى سۈرئەتلىك ئېقىم ئېچىلىدۇ، يەتكۈزۈلگەندىن كېيىن دەرھال FIN بىلەن يېزىش يۆنىلىشى تاقلىنىدۇ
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
    println!("{} بېيت قابىل قىلدى", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

تولۇق كودنى [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) دا كۆرۈڭ.

### `SlabPage` ۋە `LocalSlabPool`

`SlabPage` خاتلىق ئورۇنلۇق arena دىن كېلىدىغان قايتا ئىشلىتىش بېيتى بولۇپ، `SLAB_CAP` 2 KiB. ئۇ `mpath_link::OwnedBuf` نى ئىجرا قىلىدۇ، ۋە باش قۇرۇلمىسىدا ساقلانغان بوشلۇقنى خاتىرىلەيدۇ:

- `clear` / `copy_from` / `try_copy_from`：ئوخشاش مېمورىلا بۆلىكىنى قايتا ئىشلىتىپ مەزمۇننى يېزىپ چىقىرىدۇ.
- `reserve_head` / `advance` / `unadvance`：يول ئۈستىدە يەرلىك ھالدا باش قۇرۇلما قوشۇش، باش قۇرۇلما ئېلىۋېتىش، يۈكنى يۆتكەلمەيدۇ.
- `prepare_for_rx` / `prepare_len`：قوبۇلدىن بۇرۇن ئۇزۇنلۇق ۋە يېزىش رايونىنى تەڭشەيدۇ.

`LocalSlabPool::new(prealloc)` ئارېنانى ئالدىن تەقسىملەيدۇ، `take` كۆڭۈلدىكى بەتنى ئالىدۇ، `take_for(cap)` بولسا `cap` نى سىغدۇرالايدىغان ئەڭ كىچىك بەتنى ئالىدۇ، `SlabPage` `Drop` بىلەن دەرھال پولغا قايتۇرۇلىدۇ، `trim_idle_rss` بوش ۋاقىتتا فىزىكىلىق بەتلەرنى سىستېمىغا قايتۇرىدۇ.

### UDP ۋە TCP تاشۇغۇچلىرى

`HioUdpLink` تەڭشەلگەن بىر UDP سوكېت راۋانلايدۇ، `AsyncLink<SlabPage>` نى ئىجرا قىلىدۇ:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`：يەككە سوكېت ياكى تەرتىپلىك پورت يىغىنچىسى.
- `bind_reuse_port`：كۆپ يادرولىق worker لار ئۈچۈن ئوخشاش پورتنى ئورتاق ئىشلىتىدۇ، كېرنېل ئېقىم بويىچە بۆلىدۇ.
- قۇرۇلغاندا GSO ۋە Linux `UDP_GRO` نى تەكشۈرىدۇ؛ `with_mtu` ئېلان قىلىنغان يول MTU نى تۆۋەنلىك قىلىدۇ.
- `set_ttl` IPv4 TTL ياكى IPv6 سېكىرۈش سانىنى بەلگىلەيدۇ، `set_ecn` چىقىش ECN بەلگىسىنى ئالماشتۇرىدۇ.

`TcpLink` `[u16_be ئۇزۇنلۇق | يۈك]` شەكلىدە رامكىغا بۆلۈنگەن ئىشەنچلىك ئېقىم تەمىنلەيدۇ، `LinkCaps::RELIABLE_STREAM` نى جاكارلايدۇ ۋە 2 بايتلىق ئالدىن قالدۇرۇلغان باش قىسىم بىلەن نۆل كۆچۈرۈشلۈك `BytesMut` ماسلاشتۇرۇش بوفېرى ئارقىلىق رامكىلىق يوللاش-قوبۇل قىلىشنى قوللايدۇ (بۇنىڭدىن باشقا، كونترول قىلغىلى بولىدىغان `BytesMut` رامكىسىنى بىۋاسىتە كېسىپ چىقىدىغان `recv_frame_bytes_mut` نىمۇ تەمىنلەيدۇ). `connect` ئۇلىنىش قۇرىدۇ، `connect_reuse` بىلەن `sim_open_reuse` TCP نىڭ بىرلا ۋاقىتتا ئېچىلىشىنى قوللايدۇ، `TcpListener::bind` بىلەن `accept` ئۇلىنىشنى قوبۇل قىلىدۇ. `TcpError` بىلەن `TcpResult` خاتالىقلارنى يىغىنچاقلايدۇ.

### `HioMpConn` ۋە `HioMpListener`

`HioMpConn` يەككە سېسسىيە ئۇلىنىش ھىندىسى بولۇپ، ئاستى قاتلاملىق رېئاكتور تاقىلىشقىچە داۋاملىق ئىجرا بولىدۇ:

- `connect(link_li, peer_addr_li, cfg)`：كلىيېنت ئالماشتۇرۇش، يول `(link, peer_addr)` جۈپ بويىچە قۇرۇلىدۇ.
- `listen(link_li, cfg)`：سېرۋېر باغلانغان يول ئۈستىدە سېسسىيە قۇرىدۇ.
- `from_punched(role, path_li, cfg)`：تېۋۇش ئارقىلىق ئېلىنغان `PunchedPath` نى بىۋاسىتە ئىشلىتىدۇ، يېقىن ۋە يىراق ئۇچلارنى بىر-بىرگە ماسلاشتۇرىدۇ.
- `handle()`：يادرولار ئارىلىقىدىكى worker نىڭ `&MpShardHandle` ھىندىسىنى ئالىدۇ.
- `local_addr_li()`：ئاستى قاتلاملىق يول باغلاش ئادرېسى.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`：ئىجرا بولىۋاتقان سېسسىيەگە يول قوشۇش.
- `path_delivered_li()` / `path_rx_byte_li()`：يول-يول acked / RX بېيتلارنى يىغىپ ھېسابلايدۇ.
- `telemetry()`: تۇتۇلمايدىغان telemetry ئوقۇش ھىندىسى.
- `into_handle()`：ھىندىنى ئىستېمال قىلىپ، `MpShardHandle` نى ئېلىۋېتىپ خات ئارىلىقىدا يۆتكەيدۇ.

`HioMpListener::plan(addr, port_cnt, cfg)` پەقەت باغلاش پلانىنى خاتىرىلەيدۇ، `accept` دا hio رەنتىمى ئىچىدە پورت باغلايدۇ ۋە سېرۋېر `HioMpConn<HioUdpLink>` نى قايتۇرىدۇ؛ `plan_addr_li` بەلگىلەنگەن ئادرېسنى قايتا ئىشلىتىشكە بولىدۇ.

### ئورتاق سېسسىيە ھىندىسى `MpSessionHandle`

`HioMpConn` ۋە `MuxSessionHandle` ھەر ئىككىسى `Deref` ئارقىلىق `MpSessionHandle` نى قايتا ئىشلىتىدۇ، ئېقىم، پاكېت، قول سۈرۈش ۋە ستاتىستىكا ئۇسۇللىرى پەقەت بىر قېتىم ئىجرا قىلىنىدۇ:

- `open_stream` / `send` / `recv`：ھەقىقىي ئېقىم.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`：ناھەقىقىي پاكېت.
- `close`：يېقىپ تاشلاش.
- `wait_established` / `is_established`：قول سۈرۈش تۈگەشنى كۈتۈش ياكى سوراش.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：ستاتىستىكا ۋە يول كۆرۈنۈشى.
- `handle()`：`MpShardHandle` ھىندىسىنى ئېلىش.

### `MpShardHandle`

يادرولار ئارىلىقىدىكى كورتېگىنى ۋە رېئاكتور ئوتتۇرىسىدىكى چەكلىك ھىندىس، `send` / `recv` / `try_send` / `try_recv`، `open_stream`، `set_stream_class`، `switch_cc`، پاكېت يەتكۈزۈش-قىلىش ۋە `close` نى قوللايدۇ. ئۇ `Rc<RefCell<_>>` سېسسىيە ھالىتىنى رېئاكتور خاتىدىن سىرتقا ئېلىپ چىقىشنىڭ ئالدىنى ئالىدۇ.

### `HioMpMux` ۋە `MuxSessionHandle`

`HioMpMux` بۇرمىق سېسسىيە ID ئاساسىدا ئورتاق UDP پورتى بىلەن بىر TCP قارشى ئېلىش پورتىنى قايتا ئىشلىتىدۇ:

- `new(udp_li, tcp_listener_li)`：يەككە خاتلىق كۆپ يۆنىلىشلىك ئىشلىتىش تۈگىنىسىنى قوزغىتىدۇ.
- `register(key, cfg)`：`ObfsKey` بىلەن سېسسىيەنى تىزىمغا ئالىدۇ، `MuxSessionHandle` قايتۇرىدۇ.
- `attach_udp_link` / `attach_tcp_link`：يۆتكىلىش ياكى قايتىش تاشۇغۇچىسىنى مەۋجۇت سېسسىيەگە ئاساسلايدۇ.
- `unregister`، `has_session`، `session_cnt`، `udp_addr_li`، `udp_port_li`، `tcp_port_li`: باشقۇرۇش قاتلامى سوراقلار.
- `send_punch`：ئورتاق UDP سوكېتتىن بۇرۇلغان تېۋۇش تەكشۈرۈش پاكېتى يەتكۈزىدۇ.
- `dial_mux_tcp`：قارشى تەرەپنىڭ ئورتاق TCP قارشى ئېلىش پورتىغا ئالماشتۇرۇش ۋە تائىنلاشتۇرۇشنى تاماملايدۇ.

`MuxSessionHandle` `HioMpMux` ئىچىدە تىزىمغا ئالينغان يەككە سېسسىيە ھىندىسى:

- `session_id()`：تىزىمغا ئالغان سېسسىيە نومۇرى.
- `path_cnt()`：كۆپ يۆنىلىشلىك ئىشلىتىش تۈگىنى ئارقىلىق تىزىمغا ئالينغان نۆۋەتتىكى يول سانى.
- قالغان ئېقىم، پاكېت، قول سۈرۈش ۋە ستاتىستىكا ئۇسۇللىرى `Deref` ئارقىلىق `MpSessionHandle` نى قايتا ئىشلىتىدۇ.

`mux_driver_cfg`، `mux_runtime_builder` ۋە `tcp_rx_cap` سېرۋېر ئۈچۈن تەۋسىيە قىلىنغان تەڭشەك تەڭشىكىنى بېرىدۇ.

### تېۋۇش ئىگىسى

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) نىڭ `PunchHost` نى ئىجرا قىلىدۇ، UDP باغلاش، پورت يىغىنچىسى، TCP ئوخشاش ۋاقىتتا ئېچىش، ئۇيقا ۋە سائەت بېرىدۇ، تېۋۇش ستراتېگىيىسىنى ھەقىقىي سوكېت ئۈستىدە بىۋاسىتە ئىجرا قىلغىلى بولىدۇ.

`ObfsPunchHost::new(key, dir_client)` ئۇنىڭ ئۈستىگە يەنە بىر قەۋەت [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) راۋانلايدۇ، بارلىق تېۋۇش ستراتېگىيىلىرى بۇرمىق يوللاردا شەپپەل ئىجرا بولالايدۇ؛ `new_aead256` يۆنىلىشلىك AES-256-GCM ئاچقۇچىنى ئىشلىتىدۇ.

### مۇناسىۋەتلىك crate لار

- [hio](https://atomgit.com/net3/hio)：ئاستى قاتلاملىق تاماملاش تۈرلىك ئاسىمما رەنتىم ۋە سوكېت.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：كۆپ يوللۇق پروتوكول ھال ماخىنى.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：يول ئابستراكتورلىقى ۋە بۇفېر trait.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：بۇرمىق ۋە AEAD راۋانلاش.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：تېۋۇش ستراتېگىيىسى ۋە ھەمكارلىق.

## ئىقتىدار باھا تەپسىلاتى

${ ./bench/detail.md }
