# طبقة تكييف النقل متعدد المسارات المبنية على hio

`mpath-hio` يربط جلسات [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) الخالية من I/O بوقت تشغيل [hio](https://atomgit.com/net3/hio).

تستحوذ مهمة reactor واحدة على حالة الجلسة، بينما تدير عدة مهام إرسال واستقبال الروابط السفلية، ويتواصل المستدعون عبر الخيوط مع reactor عبر مقابض مُجزَّأة محدودة السعة. هذا crate يُنفذ التكييف فقط: حوض صفحات بلا نسخة، حوامل UDP/TCP، دمج إشارات مشترك على المنفذ، ومستضيف ثقب، دون إعادة تنفيذ وقت تشغيل hio والتبديل.

## مقارنة الأداء

${ ./bench/overview.md }

## الاستخدام والواجهات

```rust
//! يوضّح إنشاء جلسة UDP متعددة المسارات ذات رابطَين على وقت تشغيل hio ونقل تدفّق واحد.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // يربط الخادم رابطَي UDP على المنفذ 0، ولا يُحتجز المنفذ فعليًا إلا بعد accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // يربط العميل رابطَين على نفس العنوان، وينشئ مسارَين متماثلَين عبر العناوين الفعلية للخادم
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // يُفتح تدفّق مرتّب عالي السرعة، يُرسَل ثم يُغلق اتجاه الكتابة فورًا مع FIN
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
    println!("استُلم {} بايت", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

الكود الكامل في [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` و`LocalSlabPool`

`SlabPage` صفحة قابلة لإعادة الاستخدام من ساحة الخيط المحلي، `SLAB_CAP` تساوي 2 KiB. تُنفذ `mpath_link::OwnedBuf`، وتسجّل المساحة المحجوزة عبر مؤشّر الرأس:

- `clear` / `copy_from` / `try_copy_from`: إعادة كتابة المحتوى في نفس كتلة الذاكرة.
- `reserve_head` / `advance` / `unadvance`: إضافة الرأس وإزالته في مكانه على الرابط دون نقل الحمولة.
- `prepare_for_rx` / `prepare_len`: تهيئة الطول والفاصل القابل للكتابة قبل الاستقبال.

`LocalSlabPool::new(prealloc)` يُسبَق تخصيص الـ arena، و`take` يأخذ الصفحة الافتراضية، و`take_for(cap)` يأخذ أصغر صفحة تسع `cap`، و`SlabPage` تُعاد فورًا إلى المسبح مع `Drop`، و`trim_idle_rss` يعيد الصفحات الفعلية إلى النظام عند الخمول.

### حوامل UDP وTCP

`HioUdpLink` تغلّف مقبس UDP محسَّنًا وتنفّذ `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: مقبس واحد أو حوض منافذ تسلسلي.
- `bind_reuse_port`: مشاركة المنفذ نفسه بين عمّال متعدّدي النواة، مع تفويض التوزيع حسب التدفّق إلى النواة.
- يكتشف GSO و`UDP_GRO` في Linux وقت الإنشاء؛ `with_mtu` يتجاوز MTU المسار المُعلَن.
- `set_ttl` يضبط TTL في IPv4 أو عدد القفزات في IPv6، `set_ecn` يبدّل علامَة ECN الصادرة.

يوفر `TcpLink` تدفقًا موثوقًا بتجزئة الإطارات بصيغة `[u16_be الطول | الحمولة]`، ويعلن عن `LinkCaps::RELIABLE_STREAM`، ويدعم الإرسال والاستلام بتجزئة بدون نسخ عبر ترويسة محجوزة من بايْتَين ومعه `hio::buf::ByteBufMut` (ويوفر أيضًا `recv_frame_bytes_mut` لاستخراج إطار `BytesMut` قابل للتحكّم بشكل مباشر). ويُنشئ `connect` التوافق، ويدعم `connect_reuse` و`sim_open_reuse` الفتح المتزامن للـ TCP، ويقبل `TcpListener::bind` و`accept` الاتصالات. وتلخّص `TcpError` و`TcpResult` الأخطاء.

### `HioMpConn` و`HioMpListener`

`HioMpConn` مقبض توصيل لجلسة واحدة، يستمرّ reactor السفلي في العمل حتى الإغلاق:

- `connect(link_li, peer_addr_li, cfg)`: يقرّب العميل، وتُنشأ المسارات كأزواج حسب `(link, peer_addr)`.
- `listen(link_li, cfg)`: ينشئ الخادم الجلسة على الرابط المرتبط.
- `from_punched(role, path_li, cfg)`: تستخدم `PunchedPath` الناتج عن الثقب مباشرةً، مع الحفاظ على تطابق واحد لواحد بين المحلي والبعيد.
- `handle()`: تحصل على `&MpShardHandle` لعمّال متعدّدي النواة.
- `local_addr_li()`: عنوان ربط الرابط السفلي.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: إضافة مسار ساخنة إلى جلسة عاملة.
- `path_delivered_li()` / `path_rx_byte_li()`: تجميع البايتات المُؤكَّدة / المستقبلة لكل مسار.
- `telemetry()`: مقبض قراءة telemetry غير حابس.
- `into_handle()`: تستهلك المقبض وتُخرج `MpShardHandle` للنقل بين الخيوط.

`HioMpListener::plan(addr, port_cnt, cfg)` تسجّل خطة الربط فقط، وعند `accept` تربط المنفذ داخل وقت تشغيل hio وتُرجع `HioMpConn<HioUdpLink>` لجهة الخادم؛ `plan_addr_li` تتيح إعادة استخدام عنوان محدَّد.

### مقبض الجلسة المشترك `MpSessionHandle`

`HioMpConn` و`MuxSessionHandle` كلاهما يعيد استخدام `MpSessionHandle` عبر `Deref`، فتُنفَّذ أساليب التدفّق والباكتات والاصطلاح والإحصاءات مرة واحدة:

- `open_stream` / `send` / `recv`: تدفّق موثوق.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: باكتات غير موثوقة.
- `close`: إغلاق أنيق.
- `wait_established` / `is_established`: انتظار أو استعلام عن اكتمال الاصطلاح.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: إحصاءات ولقطة مسارات.
- `handle()`: تحصل على `MpShardHandle`.

### `MpShardHandle`

مقبض محدود بين الخيوط المتزامنة متعدّدة النواة وreactor، يدعم `send` / `recv` / `try_send` / `try_recv`، `open_stream`، `set_stream_class`، `switch_cc`، إرسال واستقبال الباكتات، و`close`. يُجنّب نقل حالة الجلسة `Rc<RefCell<_>>` خارج خيط reactor.

### `HioMpMux` و`MuxSessionHandle`

`HioMpMux` يعيد استخدام منفذ UDP مشترك ومنفذ TCP للاستماع حسب معرف جلسة مُعمّى:

- `new(udp_li, tcp_listener_li)`: يُطلق مجمّع إشارات أحادي الخيط.
- `register(key, cfg)`: تسجيل جلسة بـ `ObfsKey`، تُرجع `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: ربط حوامل متنقلة أو احتياطية بجلسة قائمة.
- `unregister`، `has_session`، `session_cnt`، `udp_addr_li`، `udp_port_li`، `tcp_port_li`: استعلامات إدارة.
- `send_punch`: إرسال حزمة استكشاف ثقب مُعمّاة عبر مقبس UDP المشترك.
- `dial_mux_tcp`: الاتصال بمنفذ TCP للاستماع المشترك لدى الطرف الآخر وإتمام المصادقة.

`MuxSessionHandle` مقبض جلسة واحدة مسجَّلة داخل `HioMpMux`:

- `session_id()`: رقم الجلسة المسجَّلة.
- `path_cnt()`: عدد المسارات المسجَّلة حاليًا عبر المجمّع.
- بقية أساليب التدفّق والباكتات والاصطلاح والإحصاءات تُعاد من خلال `Deref` إلى `MpSessionHandle`.

`mux_driver_cfg` و`mux_runtime_builder` و`tcp_rx_cap` تُقدّم إعدادات موصى بها لجهة الخادم.

### مستضيف الثقب

`HioPunchHost` تنفّذ `PunchHost` في [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)، وتوفّر ربط UDP، حوض منافذ، فتح TCP متزامن، نوم وساعة، ما يتيح تنفيذ استراتيجيات الثقب مباشرة على مقابس حقيقية.

`ObfsPunchHost::new(key, dir_client)` تضيف طبقة [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) فوق ذلك، لتمكين جميع استراتيجيات الثقب من العمل بشفافية على روابط مُعمّاة؛ `new_aead256` تستخدم مفاتيح AES-256-GCM اتجاهية.

### crates ذات صلة

- [hio](https://atomgit.com/net3/hio): وقت تشغيل غير متزامن بنمط الإتمام السفلي والمقابس.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): آلة حالة بروتوكول المسارات المتعددة.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): تجريد الروابط وسمات المخازن.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): التعمية وتغليف AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): استراتيجيات الثقب والتنسيق.

## تفاصيل تقييم الأداء

${ ./bench/detail.md }
