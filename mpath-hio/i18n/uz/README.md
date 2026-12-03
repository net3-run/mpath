# hio asosidagi koʻp yoʻl transport moslash qatlami

`mpath-hio` sans-I/O [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) sessiyasini [hio](https://atomgit.com/net3/hio) runtime'ga ulaydi.

Bir reaktor vazifasi sessiya holatini saqlaydi, bir nechta yuborish/qabul vazifalari pastki qatlam kanallarini harakatga keltiradi, kross-trad amaldorlar chegaralangan shard handle orqali reaktor bilan muloqot qiladi. Ushbu crate faqat moslash qatlami: nol nusxali sahifa havuzi, UDP/TCP noziyori, umumiy port multiplexing va punch host; hio runtime va jadvalini takrorlamaydi.

## Performans solishtirishi

${ ./bench/overview.md }

## Ishlatish va interfeys

```rust
//! hio runtime'ga ikki kanalli UDP koʻp yoʻnalishli sessiya oʻrnatib bitta oqim uzatish namoyishi.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Server 0 portda ikkita UDP kanalini bogʻlaydi, accept'dan keyinagina real port egallaydi
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Mijoz xuddi shu manzilda ikkita kanalini bogʻlaydi va serverning real manzili bilan simmetrik ikkita yoʻl oʻrnatadi
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Bitta tartibli tezkor oqim ochadi, yuborishdan keyin darhol FIN bilan yozish yoʻnalishini yopadi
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
    println!("{} bayt qabul qilindi", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Toʻliq kod [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) da.

### `SlabPage` va `LocalSlabPool`

`SlabPage` — thread-loyita arenadan olinadigan qayta ishlatiladigan sahifa, `SLAB_CAP` 2 KiB. U `mpath_link::OwnedBuf` ni amalga oshiradi va sarlavha kursori orqali zaxira joy yozib boradi:

- `clear` / `copy_from` / `try_copy_from`: bir xil xotira bloki ichida kontentni qayta yozadi.
- `reserve_head` / `advance` / `unadvance`: kanalda joyida sarlavha qoʻshish/olib tashlash, yukni koʻchirmaydi.
- `prepare_for_rx` / `prepare_len`: qabul qilishdan oldin uzunlik va yozilish oraligʻini tayyorlaydi.

`LocalSlabPool::new(prealloc)` oromni oldindan ajratib olish, `take` standart sahifani olish, `take_for(cap)` `cap` sig'adigan eng kichik sahifani olish, `SlabPage` `Drop` orqali darhol pulga qaytariladi, `trim_idle_rss` bo'sh turganda fizik sahifalarni tizimga qaytaradi.

### UDP va TCP noziyori

`HioUdpLink` sozlangan UDP socketni oʻrashadi, `AsyncLink<SlabPage>` ni amalga oshiradi:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: yagona socket yoki ketma-ket port havuzi.
- `bind_reuse_port`: koʻp yadroli workerlarga bir portni ulashish, kernel oqim boʻyicha taqsimlaydi.
- Qurilishda GSO va Linux `UDP_GRO` aniqlanadi; `with_mtu` e'lon qilingan yoʻl MTU'ni qoplash uchun ishlatiladi.
- `set_ttl` IPv4 TTL yoki IPv6 sakrashlar sonini oʻrnatadi, `set_ecn` chiqish ECN belgisini almashtiradi.

`TcpLink` `[u16_be uzunlik | yuklama]` formatida kadrllashtirilgan ishonchli oqimni taqdim etadi, `LinkCaps::RELIABLE_STREAM` e'lon qiladi va 2 baytli zaxira sarlavha hamda `hio::buf::ByteBufMut` yordamida noldan nusxalanish bilan kadrllashtirilgan yuborish-qabul qilishni qo'llab-quvvatlaydi (qo'shimcha ravishda `recv_frame_bytes_mut` boshqariladigan `BytesMut` kadrini to'g'ridan-to'ri ajratib beradi). `connect` aloqani o'rnatadi, `connect_reuse` va `sim_open_reuse` TCP bir vaqtda ochishni qo'llab-quvvatlaydi, `TcpListener::bind` va `accept` ulanishlarni qabul qiladi. `TcpError` va `TcpResult` xatoliklarni umumlashtiradi.

### `HioMpConn` va `HioMpListener`

`HioMpConn` yagona sessiya ulanish handle'i, pastki reaktor yopilguncha ishlashni davom ettiradi:

- `connect(link_li, peer_addr_li, cfg)`: mijoz diallash, yoʻllar `(link, peer_addr)` juftlari boʻyicha oʻrnatiladi.
- `listen(link_li, cfg)`: server oʻziga bogʻlangan kanalda sessiya oʻrnatadi.
- `from_punched(role, path_li, cfg)`: punch orqali olingan `PunchedPath` ni toʻgʻridan-toʻgʻri ishlatadi, mahalliy va uzoq tomonlar bir-birga mos boʻladi.
- `handle()`: kross-yadro worker uchun `&MpShardHandle` ni oladi.
- `local_addr_li()`: pastki kanal bogʻlash manzili.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: ishlayotgan sessiyaga issiq yoʻl qoʻshish.
- `path_delivered_li()` / `path_rx_byte_li()`: yoʻl boʻyicha jamlanmi acked / RX baytlar.
- `telemetry()`: ega boʻlmagan telemetry o'qish handle'i.
- `into_handle()`: handle'ni iste'mol qiladi, `MpShardHandle` ni kross-trad harakat uchun oladi.

`HioMpListener::plan(addr, port_cnt, cfg)` faqat bogʻlash rejasini yozib oladi, `accept` da hio runtime ichida portlarni bogʻlab server `HioMpConn<HioUdpLink>` qaytaradi; `plan_addr_li` belgilangan manzilni qayta ishlatadi.

### Umumiy sessiya handle'i `MpSessionHandle`

`HioMpConn` va `MuxSessionHandle` ikkalasi ham `Deref` orqali `MpSessionHandle` ni qayta ishlatadi, oqim, datagram, qoʻl silkitish va statistika usullari bir marta amalga oshiriladi:

- `open_stream` / `send` / `recv`: ishonchli oqim.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: ishonchsiz datagramlar.
- `close`: mehribon yopish.
- `wait_established` / `is_established`: qoʻl silkitish toʻliqligini kutish yoki soʻrash.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: statistika va yoʻl snapshotlari.
- `handle()`: `MpShardHandle` ni oladi.

### `MpShardHandle`

Kross-trad koronlar va reaktor orasidagi chegaralangan handle, `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagram yuborish/qabul va `close` ni qoʻllab-quvvatlaydi. U `Rc<RefCell<_>>` sessiya holatini reaktor thread'idan tashqariga olib chiqishdan saqlaydi.

### `HioMpMux` va `MuxSessionHandle`

`HioMpMux` aralashtirilgan sessiya ID boʻyicha umumiy UDP port va bitta TCP tinglash portini qayta ishlatadi:

- `new(udp_li, tcp_listener_li)`: yagona threadli multiplexerni ishga tushiradi.
- `register(key, cfg)`: `ObfsKey` orqali sessiya roʻyxatidan oʻtish, `MuxSessionHandle` qaytaradi.
- `attach_udp_link` / `attach_tcp_link`: sayr yoki zaxira noziyorni mavjud sessiyaga ulaydi.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: boshqaruv yuzi soʻrovlar.
- `send_punch`: umumiy UDP socketdan aralashtirilgan punch oʻqish paketini yuboradi.
- `dial_mux_tcp`: qarshi tomonning umumiy TCP tinglash portiga dial qilib avtentsifikatsiyani yakunlaydi.

`MuxSessionHandle` — `HioMpMux` ichidagi roʻyxatdan oʻtgan yagona sessiya handle'i:

- `session_id()`: roʻyxatdan oʻtgan sessiya raqami.
- `path_cnt()`: multiplexer orqali roʻyxatdan oʻtgan joriy yoʻllar soni.
- Qolgan oqim, datagram, qoʻl silkitish va statistika usullari `Deref` orqali `MpSessionHandle` dan qayta ishlatiladi.

`mux_driver_cfg`, `mux_runtime_builder` va `tcp_rx_cap` server uchun tavsiya etilgan sozlamalarni beradi.

### Punch host

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) ning `PunchHost` ini amalga oshiradi, UDP bogʻlash, port havuzi, TCP bir vaqtda ochish, uxlash va soatni taqdim etadi, punch strategiyalari toʻgʻridan-toʻgʻri haqiqiy socketlarda ishlashini ta'minlaydi.

`ObfsPunchHost::new(key, dir_client)` ustiga [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) qatlamini qoʻshadi, barcha punch strategiyalari aralashtirilgan kanallarda shaffoq ishlashini ta'minlaydi; `new_aead256` yoʻnalishli AES-256-GCM kalitdan foydalanadi.

### Aloqa qiladigan crate'lar

- [hio](https://atomgit.com/net3/hio): pastki qatlam asosiy asynchronous runtime va socket.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): koʻp yoʻnalishli protokol holat mexanizmi.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): kanal abstraksiyasi va bufer trait.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): aralashtirish va AEAD oʻrash.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): punch strategiyalari va koʻordinatsiya.

## Performans baholash tafsilotlari

${ ./bench/detail.md }
