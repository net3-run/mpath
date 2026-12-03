# hio Tabanlı Çok Yollu Aktarım Uyarlama Katmanı

`mpath-hio`, I/O'suz [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) oturumlarını [hio](https://atomgit.com/net3/hio) çalışma zamanına bağlar.

Reaktör görevi oturum durumunu tutar, alım/verim görevleri alt katman bağlantılarını sürer; threadler arası çağıranlar sınırlı dilim tutamaçları üzerinden reaktörle iletişim kurar. Bu crate yalnızca uyarlamayı yapar: sıfır kopya sayfa havuzu, UDP/TCP taşıyıcılar, paylaşımlı port çoklaması ve delme konak; hio çalışma zamanını ve zamanlamasını yeniden uygulamaz.

## Performans Karşılaştırması

${ ./bench/overview.md }

## Kullanım ve Arayüz

```rust
//! hio çalışma zamanında çift bağlantılı UDP çok yollu oturum kurmayı ve bir akışın aktarılmasını gösterir.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Sunucu port 0 üzerinde iki UDP bağlantısı bağlar, port ancak accept edilince gerçekten işgal edilir
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // İstemci aynı adreste iki bağlantı bağlar ve sunucunun gerçek adresleriyle simetrik iki yol oluşturur
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Sıralı yüksek hızlı bir akış açılır, gönderim sonrası derhal FIN ile yazma yönü kapatılır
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

Tam kod [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) bağlantısında.

### `SlabPage` ve `LocalSlabPool`

`SlabPage`, thread yerel arena'dan gelen yeniden kullanılabilir bir sayfadır; `SLAB_CAP` 2 KiB'dir. `mpath_link::OwnedBuf` uygular ve başlık imleciyle ayrılmış alanı kaydeder:

- `clear` / `copy_from` / `try_copy_from`: Aynı bellek bloğunu yeniden kullanarak içeriği yazar.
- `reserve_head` / `advance` / `unadvance`: Bağlantı üzerinde başlığı yerinde ekler/kaldırır, yükü taşımadan.
- `prepare_for_rx` / `prepare_len`: Alım öncesi uzunluğu ve yazılabilir aralığı düzenler.

`LocalSlabPool::new(prealloc)`, arena'yı önceden ayırır, `take` varsayılan sayfayı alır, `take_for(cap)`, `cap` değerini sığdıracak en küçük sayfayı alır, `SlabPage`, `Drop` ile derhal havuza iade edilir, `trim_idle_rss`, boşta iken fiziksel sayfaları sisteme geri verir.

### UDP ve TCP Taşıyıcılar

`HioUdpLink`, ayarlanmış bir UDP socket'i sarmalar ve `AsyncLink<SlabPage>` uygular:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: Tek socket veya sıralı port havuzu.
- `bind_reuse_port`: Çok çekirdekli worker'ların aynı portu paylaşmasını sağlar; akış dağıtımını çekirdeğe devreder.
- Kurulumda GSO ve Linux `UDP_GRO`'yu algılar; `with_mtu` duyurulan yol MTU'sunu geçersiz kılar.
- `set_ttl` IPv4 TTL veya IPv6 sıçrama sayısını ayarlar; `set_ecn` giden ECN işaretlemesini anahtarlar.

`TcpLink`, `[u16_be uzunluk | yük]` çerçevelemeli güvenilir bir akış sunar; `LinkCaps::RELIABLE_STREAM` beyan eder ve 2 baytlık yedek başlık ile `hio::buf::ByteBufMut` sayesinde sıfır kopyalı çerçeve alım-verimini destekler (ayrıca `recv_frame_bytes_mut`, yönetilebilir bir `BytesMut` çerçevesini doğrudan dilimleyerek sunar). `connect` bağlantıyı kurar; `connect_reuse` ve `sim_open_reuse`, TCP eşzamanlı açmayı destekler; `TcpListener::bind` ve `accept`, bağlantıları kabul eder. `TcpError` ve `TcpResult`, hataları bir araya getirir.

### `HioMpConn` ve `HioMpListener`

`HioMpConn`, tek oturum bağlantı tutamacıdır; alt reaktör kapatılana dek çalışmaya devam eder:

- `connect(link_li, peer_addr_li, cfg)`: İstemci aranma; yollar `(link, peer_addr)` çiftleri olarak kurulur.
- `listen(link_li, cfg)`: Sunucu bağlı bağlantıda oturum açar.
- `from_punched(role, path_li, cfg)`: Delme ile elde edilen `PunchedPath`'i doğrudan kullanır; yerel ve uzak bir-bir eşlemesini korur.
- `handle()`: Çekirdekler arası worker'ın `&MpShardHandle`'ini elde eder.
- `local_addr_li()`: Alt katman bağlantısının bağlı adresi.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: Çalışan oturuma çalışırken yol ekleme.
- `path_delivered_li()` / `path_rx_byte_li()`: Yol bazında kümülatif acked / RX bayt.
- `telemetry()`: Tutamayan telemetri okuma tutamacı.
- `into_handle()`: Tutamacı tüketir; `MpShardHandle`'i threadler arası taşımak için alır.

`HioMpListener::plan(addr, port_cnt, cfg)` yalnızca bağlama planını kaydeder; `accept`'te hio çalışma zamanında portu bağlar ve sunucu tarafı `HioMpConn<HioUdpLink>`'i döndürür; `plan_addr_li` belirli bir adresi yeniden kullanabilir.

### Paylaşımlı Oturum Tutamacı `MpSessionHandle`

`HioMpConn` ve `MuxSessionHandle`, `Deref` üzerinden `MpSessionHandle`'i yeniden kullanır; akış, datagram, el sıkışma ve istatistik yöntemleri yalnız bir kez uygulanır:

- `open_stream` / `send` / `recv`: Güvenilir akış.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: Güvenilmez datagram.
- `close`: Düzgün kapanış.
- `wait_established` / `is_established`: El sıkışmanın tamamlanmasını bekleme veya sorgulama.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: İstatistik ve yol anlık görüntüsü.
- `handle()`: `MpShardHandle`'i elde eder.

### `MpShardHandle`

Çekirdekler arası koro ile reaktör arasındaki sınırlı tutamaç; `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, datagram alım/verimi ve `close`'u destekler. `Rc<RefCell<_>>` oturum durumunu reaktör threadi dışına taşımaktan kaçınır.

### `HioMpMux` ve `MuxSessionHandle`

`HioMpMux`, karışık oturum kimliğiyle paylaşımlı UDP portu ve bir TCP dinleme portunu yeniden kullanır:

- `new(udp_li, tcp_listener_li)`: Tek threadli çoklamacıyı başlatır.
- `register(key, cfg)`: `ObfsKey` ile oturum kaydeder ve `MuxSessionHandle` döndürür.
- `attach_udp_link` / `attach_tcp_link`: Gezinen veya geri dönüş taşıyıcıları mevcut oturuma bağlar.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: Yönetim düzlemi sorguları.
- `send_punch`: Paylaşımlı UDP socket'inden karışık delme keşif paketi gönderir.
- `dial_mux_tcp`: Uzak uç paylaşımlı TCP dinleme portuna aranma yapar ve kimlik doğrulamayı tamamlar.

`MuxSessionHandle`, `HioMpMux` içinde kayıtlı tek oturum tutamacıdır:

- `session_id()`: Kayıtlı oturum numarası.
- `path_cnt()`: Çoklamacı üzerinden kayıtlı mevcut yol sayısı.
- Diğer akış, datagram, el sıkışma ve istatistik yöntemleri `Deref` üzerinden `MpSessionHandle`'i yeniden kullanır.

`mux_driver_cfg`, `mux_runtime_builder` ve `tcp_rx_cap`, sunucu için önerilen yapılandırmayı sağlar.

### Delme Konak

`HioPunchHost`, [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) içindeki `PunchHost`'u uygular; UDP bağlama, port havuzu, TCP eşzamanlı açma, uyku ve saat sağlayarak delme stratejilerinin gerçek socket'lerde doğrudan çalışmasını mümkün kılar.

`ObfsPunchHost::new(key, dir_client)`, üzerine [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) katmanını sarar; tüm delme stratejilerinin karışık bağlantıda şeffaf çalışmasını sağlar. `new_aead256` yönlenme AES-256-GCM anahtarını kullanır.

### İlgili crate'ler

- [hio](https://atomgit.com/net3/hio): Alt katman tamamlayıcı asenkron çalışma zamanı ve socket.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): Çok yollu protokol durum makinesi.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): Bağlantı soyutlaması ve tampon trait.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): Karıştırma ve AEAD sarması.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): Delme stratejileri ve koordinasyon.

## Performans Ölçüm Ayrıntıları

${ ./bench/detail.md }
