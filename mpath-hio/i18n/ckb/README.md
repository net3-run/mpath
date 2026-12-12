# چینەی گونجاندنی گواستنەوەی چەندڕێگای بە پشتبەستن بە hio

`mpath-hio` دانوستاندنی [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)ی sans-I/O بە ڕان‌تایمی [hio](https://atomgit.com/net3/hio)وە دەبەستێتەوە.

ئەرکێکی reactor دۆخی دانوستاندنەکە هەڵدەگرێت، چەند ئەرکی ناردن و وەرگرتنیش پەیوەندییەکانی چینەی خوارەوە هەڵدەدەن؛ لایەنگرانی نێوان-تێرەد بە دەستەواژەی پارچەبەندیی سنووردارەوە لەگەڵ reactor پەیوەندی دەکەن. ئەم crate تەنها گونجاندن ئەنجام دەدات: کۆگای لاپەڕەی بێ‌کۆپی، هەڵگری UDP/TCP، چەندڕێکردنی هاوبەشی پۆرت و میزبانی تونێلکردن؛ ڕان‌تایم و ڕێکخستنی hio دووبارە جێبەجێ ناکاتەوە.

## بەراوردکردنی کارایی

${ ./bench/overview.md }

## بەکارهێنان و ڕووکارەکان

```rust
//! نموونەی دروستکردنی دانوستاندنی چەندڕێگای UDP بە دوو پەیوەندی لەسەر ڕان‌تایمی hio و گواستنەوەی ڕەوتێک.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // لایەنی سێرڤەر دوو پەیوەندیی UDP لەسەر پۆرتی 0 دەبەستێتەوە و تەنها دوای acceptکردن بەڕاستی پۆرتەکە داگیر دەکات
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // لایەنی کلایەنت دوو پەیوەندی لە هەمان ناونیشندا دەبەستێتەوە و بە ناونیشانی ڕاستەقینەی سێرڤەر دوو ڕێڕەوی هاوسەنگ دروست دەکات
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // ڕەوتێکی ڕیزبەندی‌کراو و خێرا دەکاتەوە، دوای ناردن دەستبەجێ ئاراستەی نووسین بە FIN دادەخات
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
    println!("{} بایت وەرگیرا", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

کۆدی تەواو لە [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs)دا هەیە.

### `SlabPage` و `LocalSlabPool`

`SlabPage` لاپەڕەیەکی دووبارەبەکارهێنراوە لە arenaی تایبەت بە تێرەدەکە، و `SLAB_CAP` بریتییە لە 2 KiB. ئەمە `mpath_link::OwnedBuf` جێبەجێ دەکات و بە کۆرسەی سەرەوە بۆشاییی پێشوەختەڕێزکراو تۆمار دەکات:

- `clear` / `copy_from` / `try_copy_from`: هەمان بیرگە دووبارە بەکاربهێنە و ناوەڕۆکەکە نوێ بکەرەوە.
- `reserve_head` / `advance` / `unadvance`: لەسەر پەیوەندییەکە سەرەوە زیاد بکە یان لاببە، بەبێ گواستنەوەی بارەکە.
- `prepare_for_rx` / `prepare_len`: پێش وەرگرتن درێژی و مەودای نووسین ڕێکبخە.

`LocalSlabPool::new(prealloc)` arenaیەکی پێشوەختە تەرخان دەکات؛ `take` لاپەڕەی بنەڕەتی وەردەگرێت، `take_for(cap)` بچووکترین لاپەڕەی گونجاو بۆ `cap` وەردەگرێت، `SlabPage` لەگەڵ `Drop` دەستبەجێ بگەڕێندرێتەوە بۆ کۆگاکە، و `trim_idle_rss` لە کاتی بێکاریدا لاپەڕە فیزیکییەکان بگەڕێنێتەوە بۆ سیستەم.

### هەڵگرەکانی UDP و TCP

`HioUdpLink` socketێکی UDPی ڕێکخراو دەپێچێتەوە و `AsyncLink<SlabPage>` جێبەجێ دەکات:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: socketێکی تاک یان کۆگای پۆرتی ڕیزبەندی.
- `bind_reuse_port`: بۆ workerە چەند-ناوکەییەکان هەمان پۆرت هاوبەش بکە و وەسفکردنی پەیامەکان بەپێی ڕەوت بەسەر کێرنێلدا دابەش بکە.
- لە کاتی دروستکردندا GSO و `UDP_GRO`ی Linux دەدۆزێتەوە؛ `with_mtu` MTUی ڕێڕەوی ڕاگەیەنراو دەگۆڕێت.
- `set_ttl` TTLی IPv4 یان ژمارەی هەنگاوەکانی IPv6 دیاری دەکات، `set_ecn` نیشانەکانی ECNی دەرچوو دەگۆڕێت.

`TcpLink` ڕەوتێکی متمانەپێکراو بە چوارچێوەی `[درێژی بە u16_be | بار]` پێشکەش دەکات، `LinkCaps::RELIABLE_STREAM` ڕادەگەیەنێت و بە سەرەوەی تەرخانکراوی 2 بایت و `BytesMut`ی بێ‌کۆپی، بیرگەی پێشوەختەڕێزکراو بۆ وەرگرتن و ناردنی چوارچێوەگونجاو پشتگیری دەکات (هەروەها `recv_frame_bytes_mut` پێشکەش دەکات کە چوارچێوەی `BytesMut`ی کۆنترۆڵکراو ڕاستەوخۆ دەبڕێتەوە). `connect` پەیوەندی دروست دەکات، `connect_reuse` و `sim_open_reuse` پشتگیری لە کردنەوەی هاوکاتی TCP دەکەن، `TcpListener::bind` و `accept` پەیوەندییەکان قبوڵ دەکەن. `TcpError` و `TcpResult` هەموو هەڵەکان کۆدەکەنەوە.

### `HioMpConn` و `HioMpListener`

`HioMpConn` دەستەواژەی پەیوەندیی دانوستاندنێکی تاکە؛ reactorی چینەی خوارەوە تا داخستنی پەیوەندی بەردەوام دەبێت لە کارکردن:

- `connect(link_li, peer_addr_li, cfg)`: لایەنی کلایەنت پەیوەندی دەکات و ڕێڕەوکان بەپێی جوتی `(link, peer_addr)` دروست دەکرێن.
- `listen(link_li, cfg)`: لایەنی سێرڤەر دانوستاندنێک لەسەر پەیوەندیی پێشتر بەستراو دروست دەکات.
- `from_punched(role, path_li, cfg)`: ڕاستەوخۆ `PunchedPath`ی بەدەستهاتوو لە تونێلکردن بەکاربهێنە و هاوتاکردنی تاک‌بە‌تاک لە نێوان لایەنی ناوخۆ و دوورمەودا بپارێزە.
- `handle()`: `&MpShardHandle` بۆ workerە نێوان-ناوکەییەکان بەدەست بهێنە.
- `local_addr_li()`: ناونیشانی بەستراوی پەیوەندیی چینەی خوارەوە.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: ڕێڕەوی نوێ بە شێوەی گەرم بۆ دانوستاندنی لەکاردا زیاد بکە.
- `path_delivered_li()` / `path_rx_byte_li()`: بۆ هەر ڕێڕەوێک بایتهای acked / RX کۆبکەرەوە.
- `telemetry()`: دەستەواژەی خوێندنەوەی telemetry کە دانوستاندنەکە هەڵناگرێت.
- `into_handle()`: دەستەواژەکە بەکاربهێنە و `MpShardHandle` وەرگرە بۆ گواستنەوەی نێوان تێرەدەکان.

`HioMpListener::plan(addr, port_cnt, cfg)` تەنها پلانی بەستن تۆمار دەکات؛ لە کاتی `accept`دا پۆرتەکان لەناو ڕان‌تایمی hioدا دەبەستێتەوە و `HioMpConn<HioUdpLink>`ی لایەنی سێرڤەر دەگەڕێنێتەوە؛ `plan_addr_li` دەتوانێت ناونیشانە دیاریکراوەکان دووبارە بەکاربهێنێت.

### دەستەواژەی هاوبەشی دانوستاندن `MpSessionHandle`

`HioMpConn` و `MuxSessionHandle` هەردووکیان بە `Deref`ەوە `MpSessionHandle` هاوبەش دەکەن؛ ڕێبازەکانی ڕەوت، داتایگرام، دەستپێکردن و ئامار تەنها جارێک جێبەجێ دەکرێن:

- `open_stream` / `send` / `recv`: ڕەوتی متمانەپێکراو.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: داتایگرامی نە-متمانەپێکراو.
- `close`: داخستنی نەرم.
- `wait_established` / `is_established` چاوەڕوانکردن یان پشکنینی تەواوبوونی دەستپێک.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into` ئامار و وێنەی ساتیی ڕێڕەو.
- `handle()` بەدەستهێنانی `MpShardHandle`.

### `MpShardHandle`

دەستگیرێکی سنووردار لەنێوان کۆرۆتینی نێوان-ناوک و reactor، کە پشتگیری لە `send` / `recv` / `try_send` / `try_recv`، `open_stream`، `set_stream_class`، `switch_cc`، ناردن و وەرگرتنی داتاقۆپ و `close` دەکات. ئەمە ڕێگری لە بردنی دۆخی دانوستاندنی `Rc<RefCell<_>>` بۆ دەرەوەی تریادی reactor دەکات.

### `HioMpMux` و `MuxSessionHandle`

`HioMpMux` بە پشتبەستن بە ناسنامەی دانوستاندنی تێکەڵکراو، پۆرتێکی هاوبەشی UDP و پۆرتێکی چاودێریی TCP لەلایەن چەند دانوستاندنەوە بەکاردەهێنێت:

- `new(udp_li, tcp_listener_li)`: دەستپێکردنی مالتی‌پلێکسەرێکی تاکەتریاد.
- `register(key, cfg)`: تۆمارکردنی دانوستاندن بە `ObfsKey` و گەڕاندنی `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: پەیوەستکردنی هەڵگری گەڕان یان گەڕانەوە بە دانوستاندنێکی هەبوو.
- `unregister`، `has_session`، `session_cnt`، `udp_addr_li`، `udp_port_li`، `tcp_port_li`: پشکنینی ڕووی بەڕێوەبردن.
- `send_punch`: ناردنی پاکێتی تاقیکردنەوەی سوراخکردنی تێکەڵکراو لە socketی هاوبەشی UDP.
- `dial_mux_tcp`: پەیوەستبوون بە پۆرتی چاودێریی TCPی هاوبەشی لای بەرامبەر و تەواوکردنی پشتڕاستکردنەوە.

`MuxSessionHandle` دەستگیرێکی تاکەدانوستاندنە کە لەناو `HioMpMux` تۆمار کراوە:

- `session_id()`: ناسنامەی دانوستاندنی تۆمارکراو.
- `path_cnt()`: ژمارەی ڕێڕەوی ئێستای تۆمارکراو لەلایەن مالتی‌پلێکسەرەوە.
- مێتۆدەکانی دیکەی ڕەوت، داتاقۆپ، دەستپێک و ئامار، لە ڕێگەی `Deref`ەوە `MpSessionHandle` بەکاردەهێنن.

`mux_driver_cfg`، `mux_runtime_builder` و `tcp_rx_cap` ڕێنماییە پێشنیارکراوەکانی لای خزمەتگوزار دەدەن.

### میزبانی سوراخکردن

`HioPunchHost` جێبەجێکەری `PunchHost`ی [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)ە و بەستنی UDP، کۆمەڵەی پۆرت، کردنەوەی هاوکاتی TCP، خەوتن و کاتژمێر دابین دەکات، بۆ ئەوەی سیاسەتی سوراخکردن ڕاستەوخۆ لەسەر socketی ڕاستەقینە کار بکات.

`ObfsPunchHost::new(key, dir_client)` چینێکی دیکەی [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) لەسەر ئەمە دەپێچێت، بۆ ئەوەی هەموو سیاسەتەکانی سوراخکردن بە شێوەیەکی شەفاف لەسەر ڕێڕەوی تێکەڵکراو کار بکەن؛ `new_aead256` کلیلی ئاراستەداری AES-256-GCM بەکاردەهێنێت.

### crate پەیوەندیدارەکان

- [hio](https://atomgit.com/net3/hio): ڕان‌تایمی ناهەماهەنگی تەواوکەر و socketی بنەڕەتی.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): ماشێنی دۆخی پرۆتۆکۆلی چەندڕێڕەو.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): ئەبستراکشن و تریاتی کاشانی ڕێڕەو.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): تێکەڵکردن و پێچاندنی AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): سیاسەت و هەماهەنگکردنی سوراخکردن.

## وردەکاریی هەڵسەنگاندنی کارایی

${ ./bench/detail.md }
