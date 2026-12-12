# hio əsaslı çox yollu ötürmə uyğunlaşdırma qatı

`mpath-hio`, sans-I/O-nun [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) sessiyalarını [hio](https://atomgit.com/net3/hio) işləmə mühitinə qoşur.

Reaktor tapşırığı sessiya vəziyyətini saxlayır, bir neçə göndəriş/qəbuz tapşırığı alt səviyyə bağlantılarını idarə edir, xeyriz xətt çağıranlar sərhəddi olan parça tutuğu vasitəsilə reaktorla əlaqə saxlayırlar. Bu crate yalnız uyğunlaşdırma edir: sıfır kopyalama səhifə poolu, UDP/TCP daşıyıcıları, paylaşılan port çoxlama və NAT deqət evi; hio işləmə mühitini və təxirə salmanı təkrar implementasiya etmir.

## Əməliyyatlıq müqayisəsi

${ ./bench/overview.md }

## İstifadə və interfeys

```rust
//! hio işləmə mühitində iki bağlantılı UDP çox yollu sessiya quraraq bir axın ötürməsinin nümayişi.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Server tərəfi port 0-da iki UDP bağlantısını bağlayır; real port yalnız accept-dən sonra tutulur
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Müştəri tərəfi eyni ünvan üzrə iki bağlantı bağlayır və serverin real ünvanına görə simmetrik iki yol qurur
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Sıralı sürətli axın açılır; göndərmədən dərhal sonra FIN ilə yazma istiqaməti bağlanır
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
    println!("{} bayt alındı", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Tam kod [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) faylında.

### `SlabPage` və `LocalSlabPool`

`SlabPage` xətt lokal arena-dan gələn təkrar istifadə olunan səhifədir, `SLAB_CAP` 2 KiB-dir. O, `mpath_link::OwnedBuf` implementasiya edir və baş kursoru ilə ehtiyat saxlanılan sahəni qeydə alır:

- `clear` / `copy_from` / `try_copy_from`: eyni yaddaş bloku ilə məzmunu yenidən yazır.
- `reserve_head` / `advance` / `unadvance`: bağlantıda əldə baş əlavə et, baş götür; yükləni köçürmə.
- `prepare_for_rx` / `prepare_len`: qəbuzdan əvvəl uzunluq və yazıla bilən intervalı düzəlt.

`LocalSlabPool::new(prealloc)` arena-nı əvvəlcədən təyinat edir, `take` standart səhifəni götürür, `take_for(cap)` `cap`-a sığan ən kiçik səhifəni götürür; `SlabPage` `Drop`-la dərhal pool-a qaytarılır, `trim_idle_rss` boş olanda fiziki səhifələri sisteminə qaytarır.

### UDP və TCP daşıyıcıları

`HioUdpLink` tənzimlənmiş UDP socket-ı qablaşdırır, `AsyncLink<SlabPage>` implementasiya edir:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: tək socket ard-ardaya port poolu.
- `bind_reuse_port`: çoxnüvəli worker-ların eyni portu paylaşması üçün, kernel-ə axına görə paylamaya tapşırır.
- Konstruksiya zamanı GSO və Linux `UDP_GRO`-yu aşkarlayır; `with_mtu` elan olunmuş yol MTU-nu əvəzləyir.
- `set_ttl` IPv4 TTL-ı və ya IPv6 at sayını təyin edir, `set_ecn` çıxış ECN nişanını dəyişdirir.

`TcpLink` `[u16_be uzunluq | yükləmə]` çərçivə bölməli etibarlı axın təqdim edir, `LinkCaps::RELIABLE_STREAM` elan edir və 2 bayt ehtiyat başı ilə sıfır kopyalama `BytesMut` uyğunlaşdırma buferi vasitəsilə çərçivə bölməli göndəriş/qəbuzu dəstəkləyir (əlavə olaraq `recv_frame_bytes_mut` idarə olunan `BytesMut` çərçivəsini birbaşa kəsmək üçün təqdim olunur). `connect` bağlantı qurur, `connect_reuse` və `sim_open_reuse` TCP eyni zaman açılmasını dəstəkləyir, `TcpListener::bind` və `accept` qoşulmaları qəbul edir. `TcpError` və `TcpResult` xətaları cəmləyir.

### `HioMpConn` və `HioMpListener`

`HioMpConn` tək sessiya qoşulma tutuğudur; alt səviyyə reaktor bağlanana qədər işləməyə davam edir:

- `connect(link_li, peer_addr_li, cfg)`: müştəri tərəfi nömrə çəkərək, yollar `(link, peer_addr)` cütləri üzrə qurulur.
- `listen(link_li, cfg)`: server tərəfi artıq bağlanmış bağlantıda sessiya qurur.
- `from_punched(role, path_li, cfg)`: NAT deqətindən alınan `PunchedPath`-dan birbaşa istifadə edir, lokal və uzaq tərəfi bir-birinə uyğun saxlayır.
- `handle()`: cross-nüvəli worker-in `&MpShardHandle` tutuğunu alır.
- `local_addr_li()`: alt səviyyə bağlantısının bağlanmış ünvanı.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: işlək sessiyaya istilik yoldan əlavə et.
- `path_delivered_li()` / `path_rx_byte_li()`: yoldan yola acked / RX baytları cəm edir.
- `telemetry()`: tutulmayan telemetria oxuma tutuğudur.
- `into_handle()`: tutuğu qəbul edərək `MpShardHandle`-ı götürür, xeyriz xətt köçürməsi üçün.

`HioMpListener::plan(addr, port_cnt, cfg)` yalnız bağlama planını qeydə alır; `accept` zamanı hio işləmə mühitində portları bağlayır və server `HioMpConn<HioUdpLink>` qaytarır; `plan_addr_li` təyin olunmuş ünvanı təkrar istifadə edə bilər.

### Paylaşılan sessiya tutuğu `MpSessionHandle`

`HioMpConn` və `MuxSessionHandle` hər ikisi `Deref` vasitəsilə `MpSessionHandle`-ı təkrar istifadə edir; axın, datagram, əl sıxış və statistika üsulları yalnız bir dəfə implementasiya olunur:

- `open_stream` / `send` / `recv`: etibarlı axın.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: etibarsız datagram.
- `close`: incən bağlanma.
- `wait_established` / `is_established`：əlverişin tamamlanmasını gözləmək və ya yoxlamaq.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：statistika və yol anlıq görüntüləri.
- `handle()`：`MpShardHandle` əldə edir.

### `MpShardHandle`

Nüvələrarası korutinlərlə reactor arasında məhdud tutacaq; `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagram göndərib-qəbul etmə və `close` əməliyyatlarını dəstəkləyir. O, `Rc<RefCell<_>>` sessiya vəziyyətinin reactor axarından kənara çıxarılmasının qarşısını alır.

### `HioMpMux` və `MuxSessionHandle`

`HioMpMux` qarışdırılmış sessiya ID-lərinə görə paylaşılan UDP portunu və bir TCP dinləmə portunu çoxlayır:

- `new(udp_li, tcp_listener_li)`：birtaxırlı multiplekseri işə salır.
- `register(key, cfg)`：sessiyanı `ObfsKey` ilə qeydiyyata alır və `MuxSessionHandle` qaytarır.
- `attach_udp_link` / `attach_tcp_link`：rouminq və ya ehtiyat daşıyıcını mövcud sessiyaya qoşur.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`：idarəetmə tərəfi sorğuları.
- `send_punch`：paylaşılan UDP soketindən qarışdırılmış deşik açma zond paketini göndərir.
- `dial_mux_tcp`：qarşı tərəfin paylaşılan TCP dinləmə portuna zəng edir və autentifikasiyanı tamamlayır.

`MuxSessionHandle` `HioMpMux` daxilində qeydiyyata alınmış tək sessiya tutacağıdır:

- `session_id()`：qeydiyyata alınmış sessiya nömrəsi.
- `path_cnt()`：multiplekser vasitəsilə qeydə alınmış cari yol sayı.
- Qalan axın, datagram, əlveriş və statistika metodları `Deref` vasitəsilə `MpSessionHandle`-i yenidən istifadə edir.

`mux_driver_cfg`, `mux_runtime_builder` və `tcp_rx_cap` server tərəfi üçün tövsiyə olunan konfiqurasiyanı verir.

### Deşik açma hostu

`HioPunchHost` [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) layihəsinin `PunchHost` interfeysini həyata keçirir; UDP bağlaması, port hovuzu, TCP-nin eyni vaxtda açılması, yuxu və saat funksiyalarını təmin edərək deşik açma strategiyalarının birbaşa real soketlər üzərində işləməsinə imkan verir.

`ObfsPunchHost::new(key, dir_client)` bunun üzərinə daha bir [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) qatı bükür və bütün deşik açma strategiyalarının qarışdırılmış kanal üzərində şəffaf işləməsini təmin edir; `new_aead256` istiqamətli AES-256-GCM açarından istifadə edir.

### Əlaqəli crate-lər

- [hio](https://atomgit.com/net3/hio)：aşağı səviyyəli tamamlanma tipli asinkron icra mühiti və soketlər.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：çoxyollu protokol vəziyyət maşını.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：kanal abstraksiyası və buferləmə trait-ləri.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：qarışdırma və AEAD bükülməsi.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：deşik açma strategiyaları və koordinasiyası.

## Performans qiymətləndirməsinin təfərrüatları

${ ./bench/detail.md }
