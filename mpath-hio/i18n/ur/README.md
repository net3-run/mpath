# hio پر مبنی ملٹی پاس ٹرانسپورٹ ایڈاپٹیشن لیئر

`mpath-hio` sans-I/O کا [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) سیشن [hio](https://atomgit.com/net3/hio) رن ٹائم پر جڑا دیتا ہے۔

ایک ری ایکٹر ٹاسک سیشن اسٹیٹ رکھتا ہے، کئی سینڈ/ریسیو ٹاسکس نچلے لنکس کو ڈرائیو کرتے ہیں، اور کراس تھریڈ کالرز باؤنڈڈ شیڈ ہینڈلز کے ذریعے ری ایکٹر سے رابطہ کرتے ہیں۔ یہ کرٹے صرف ایڈاپٹیشن کرتا ہے: زیرو-کاپی پیج پول، UDP/TCP کیاریرز، شیئرڈ پورٹ میپلکسینگ اور پچنگ ہوسٹ، hio کے رن ٹائم اور شیڈولنگ کی دوبارہ تصدیق نہیں کرتا۔

## کارکردگی کا موازنہ

${ ./bench/overview.md }

## استعمال اور انٹرفیس

```rust
//! hio رن ٹائم پر ڈوئل لنک UDP ملٹی پاس سیشن قائم کرنا اور ایک اسٹریم ٹرانسفر کرنا دکھایا گیا ہے۔

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // سرور دو UDP لنکس کو پورٹ 0 پر بائنڈ کرتا ہے، accept کے بعد ہی پورٹ واقعی اٹھاتے ہیں
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // کلایंट اسی ایڈریس پر دو لنکس بائنڈ کرتا ہے اور سرور کے اصل ایڈریس سے دو متقابل پاتھز قائم کرتا ہے
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // ایک آرڈرڈ ہائی اسپڈ اسٹریم کھولیں، بھیجنے کے فوراً بعد FIN کے ساتھ لکھنے کی سمت بند کریں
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
    println!("موصول {} بائٹس", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

مکمل کوڈ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) میں دیکھیں۔

### `SlabPage` اور `LocalSlabPool`

`SlabPage` تھریڈ لوکل آرینا سے آنے والا ری یو سیبل پیج ہے، `SLAB_CAP` 2 KiB ہے۔ یہ `mpath_link::OwnedBuf` پر عمل کرتا ہے اور ہیڈ کرسر کے ذریعے ریزرو شدہ اسپیس ریکارڈ کرتا ہے:

- `clear` / `copy_from` / `try_copy_from`: اسی میموری بلاک کو دوبارہ استعمال کر کے مواد لکھیں۔
- `reserve_head` / `advance` / `unadvance`: لنک پر اسی جگہ ہیڈ لگائیں یا ہٹائیں، لوڈ کو منتقل نہ کریں۔
- `prepare_for_rx` / `prepare_len`: ریسیپشن سے پہلے لمبائی اور لکھنے کے قابل رینج ترتیب دیں۔

`LocalSlabPool::new(prealloc)` میں arena کی پیشِ از وقت تقسیم کی جاتی ہے، `take` ڈیفالٹ پیج حاصل کرتا ہے، `take_for(cap)` وہ سب سے چھوٹا پیج لیتا ہے جس میں `cap` سمیٹ سکتا ہے، `SlabPage` `Drop` پر فوری طور پر پول میں واپس کردیا جاتا ہے، اور `trim_idle_rss` آئدل وقت میں فزیکل پیجز کو سسٹم کو واپس دیتا ہے۔

### UDP اور TCP کیاریرز

`HioUdpLink` ایک ٹیونڈ UDP ساکٹ کو ورپ کرتا ہے، `AsyncLink<SlabPage>` پر عمل کرتا ہے:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: سنگل ساکٹ یا ترتیب وار پورٹ پول۔
- `bind_reuse_port`: ملٹی کور ورکرز کے لیے اسی پورٹ کو شیئر کریں، کورنل اسٹریم کے مطابق ڈسٹریبیو کرے۔
- بناتے وقت GSO اور Linux `UDP_GRO` کی تلاش کرے؛ `with_mtu` اعلان کردہ پاتھ MTU کو اوور رائڈ کرتا ہے۔
- `set_ttl` IPv4 TTL یا IPv6 ہاپ کائونٹ سیٹ کرتا ہے، `set_ecn` آؤٹ گونگ ECN مارکر تبدیل کرتا ہے۔

`TcpLink`، `[u16_be لمبائی | پی لوڈ]` فریم بندی کے ذریعے قابلِ اعتماد اسٹریم فراہم کرتا ہے، `LinkCaps::RELIABLE_STREAM` کا اعلان کرتا ہے اور 2 بائٹس کے مخصوص ہیڈر اور زیرو-کاپی `BytesMut` کے ذریعے بفر کو ایڈجسٹ کرکے فریم بندی کے ساتھ ارسال و استقبال کی سہولت دیتا ہے (مزید برآں، `recv_frame_bytes_mut` براہِ راست قابلِ کنٹرول `BytesMut` فریمز نکالتا ہے)۔ `connect` کنکشن قائم کرتا ہے، `connect_reuse` اور `sim_open_reuse` ایک ہی وقت میں TCP کنکشن کھولنے کی سہولت دیتے ہیں، جبکہ `TcpListener::bind` اور `accept` کنکشنز قبول کرتے ہیں۔ `TcpError` اور `TcpResult` ایررز کو یکجا کرتے ہیں۔

### `HioMpConn` اور `HioMpListener`

`HioMpConn` سنگل سیشن کنکشن ہینڈل ہے، نچلے ری ایکٹر بند ہونے تک چلتا رہتا ہے:

- `connect(link_li, peer_addr_li, cfg)`: کلایंट ڈائل کرتا ہے، پاتھز `(link, peer_addr)` کے جوڑوں میں قائم ہوتے ہیں۔
- `listen(link_li, cfg)`: سرور پہلے سے بائنڈڈ لنک پر سیشن بناتا ہے۔
- `from_punched(role, path_li, cfg)`: پچنگ سے حاصل ہونے والے `PunchedPath` کا براہِ راست استعمال، مقامی اور ریموٹ کا ایک بہ ایک تطابق برقرار رکھیں۔
- `handle()`: کراس کور ورکر کا `&MpShardHandle` حاصل کریں۔
- `local_addr_li()`: نچلے لنک کا بائنڈڈ ایڈریس۔
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: چلتے سیشن میں حیات پاتھ شامل کریں۔
- `path_delivered_li()` / `path_rx_byte_li()`: ہر پاتھ کی acked / RX بائٹس کا تراکم۔
- `telemetry()`: غیر مشمولیٹی ٹیلی میٹری ریڈنگ ہینڈل۔
- `into_handle()`: ہینڈل کھپت کریں، `MpShardHandle` کراس تھریڈ نقل کے لیے لے جائیں۔

`HioMpListener::plan(addr, port_cnt, cfg)` صرف بائنڈنگ پلان ریکارڈ کرتا ہے، `accept` پر hio رن ٹائم کے اندر پورٹ بائنڈ کر کے سرور `HioMpConn<HioUdpLink>` واپس کرتا ہے؛ `plan_addr_li` مقررہ ایڈریس کی دوبارہ استعمال کرنے دیتا ہے۔

### شیئرڈ سیشن ہینڈل `MpSessionHandle`

`HioMpConn` اور `MuxSessionHandle` دونوں `Deref` کے ذریعے `MpSessionHandle` دوبارہ استعمال کرتے ہیں، اسٹریمز، ڈیٹاگرام، ہینڈ شییک اور اسٹیٹسٹکس میتھڈز صرف ایک بار ترتیب دیے جاتے ہیں:

- `open_stream` / `send` / `recv`: قابلِ اعتماد اسٹریمز۔
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: ناقابلِ اعتماد ڈیٹاگرامز۔
- `close`: شاندار بندش۔
- `wait_established` / `is_established`: ہینڈ شییک مکمل ہونے کا انتظار یا استفسار۔
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: اسٹیٹسٹکس اور پاتھ اسنॅپ شاٹس۔
- `handle()`: `MpShardHandle` حاصل کریں۔

### `MpShardHandle`

کراس کور کو روتینز اور ری ایکٹر کے درمیان باؤنڈڈ ہینڈل، `send` / `recv` / `try_send` / `try_recv`، `open_stream`، `set_stream_class`، `switch_cc`، ڈیٹاگرام سینڈ/ریسیو اور `close` سپورٹ کرتا ہے۔ یہ `Rc<RefCell<_>>` سیشن اسٹیٹ کو ری ایکٹر تھریڈ سے باہر لے جانے سے بچاتا ہے۔

### `HioMpMux` اور `MuxSessionHandle`

`HioMpMux` ابفسکٹیڈ سیشن ID کے مطابق شیئرڈ UDP پورٹ اور ایک TCP لسننگ پورٹ دوبارہ استعمال کرتا ہے:

- `new(udp_li, tcp_listener_li)`: سنگل تھریڈ میپلکسر شروع کریں۔
- `register(key, cfg)`: `ObfsKey` کے ذریعے سیشن رجسٹر کریں، `MuxSessionHandle` واپس آتا ہے۔
- `attach_udp_link` / `attach_tcp_link`: رومنگ یا فِل بیک کیاریرز کو موجودہ سیشن سے جوڑیں۔
- `unregister`، `has_session`، `session_cnt`، `udp_addr_li`، `udp_port_li`، `tcp_port_li`: انتظامی سطح کے استفسارات۔
- `send_punch`: شیئرڈ UDP ساکٹ سے ابفسکٹیڈ پچنگ پروجیکشن پیکٹ بھیجیں۔
- `dial_mux_tcp`: پیرو کے شیئرڈ TCP لسننگ پورٹ پر ڈائل کریں اور اُتھینٹکیشن مکمل کریں۔

`MuxSessionHandle` `HioMpMux` کے اندر رجسٹرڈ سنگل سیشن ہینڈل ہے:

- `session_id()`: رجسٹرڈ سیشن نمبر۔
- `path_cnt()`: میپلکسر کے ذریعے رجسٹرڈ موجودہ پاتھز کی تعداد۔
- باقی اسٹریمز، ڈیٹاگرامز، ہینڈ شییک اور اسٹیٹسٹکس میتھڈز `Deref` کے ذریعے `MpSessionHandle` دوبارہ استعمال کرتے ہیں۔

`mux_driver_cfg`، `mux_runtime_builder` اور `tcp_rx_cap` سرور کے لیے تجویز کردہ کنفیگریشن فراہم کرتے ہیں۔

### پچنگ ہوسٹ

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) کا `PunchHost` پر عمل کرتا ہے، UDP بائنڈنگ، پورٹ پول، TCP سیمولٹینیس اوپننگ، سلیپ اور کلاک فراہم کرتا ہے تاکہ پچنگ اسٹریٹجیز حقیقی ساکٹس پر براہِ راست چل سکیں۔

`ObfsPunchHost::new(key, dir_client)` اس کے اوپر ایک اور لیئر [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) لگاتا ہے تاکہ تمام پچنگ اسٹریٹجیز ابفسکٹیڈ لنکس پر شفافیت کے ساتھ چلیں؛ `new_aead256` ڈائریکشنل AES-256-GCM کلوز استعمال کرتا ہے۔

### متعلقہ کرٹے

- [hio](https://atomgit.com/net3/hio): نچلے کمپلیشن بیسڈ ایسنک رن ٹائم اور ساکٹس۔
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): ملٹی پاس پروٹوکول اسٹیٹ مشین۔
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): لنک انتزاع اور بفرنگ ٹریٹس۔
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): ابفسکشن اور AEAD ورپنگ۔
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): پچنگ اسٹریٹجیز اور تنسیق۔

## کارکردگی کے جائزے کی تفصیل

${ ./bench/detail.md }
