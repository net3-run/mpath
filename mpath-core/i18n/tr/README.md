# Çok Yollu Güvenilir Taşıma Protokolü

`MpSession`, I/O içermeyen çok yollu güvenilir taşıma durum makinesidir: çağrıcı, gelen veri gramlarını ve `Instant` değerini verir; gönderilecek veri gramlarını alır. El sıkışma, yol başına bağımsız paket numarası uzayı, yol arası seçici yeniden gönderim, akış zamanlaması ve tıkanıklık kontrolü, tamamı durum makinesi içinde gerçekleşir.

Aynı oturum, akış başına `Control` / `Highspeed` / `Smooth` gönderim kanalı seçebilir; her yol için hızlı ve yumuşak olmak üzere iki tıkanıklık kontrolü kanalı sürdürülür. Yollar eklenemez, emekli edilebilir, yerinde devralınabilir ve yeniden bağlanabilir; bu işlevler çoklu ağ kartı, gezinme ve arıza değiştirme senaryolarında kullanılır.

Çekirdek, asenkron çalışma zamanına bağımlı değildir. Hat formatı [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) üzerinden yeniden kullanılır, tıkanıklık algoritması [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) üzerinden yeniden kullanılır; asenkron sürücüler için [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ve [hio](https://atomgit.com/net3/hio) bkz.

## Performans

${ ./bench/overview.md }

## Kullanım ve Arayüz

```rust
//! Çalışma zamanı olmadan, bellek içi döngü kuyruğunda iki `MpSession` eşinin kurulup veri alışverişi yapılmasını gösterir.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Bu turdaki gönderilecek veri gramlarını çıkar, paketi eşe teslim et
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // Sunucu tarafı yerel portu önceden ayarlar, istemci sunucu yolunu aktif olarak ekler
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Gidiş-dönüş el sıkışma, her iki taraf `Active` durumuna geçene kadar
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Hızlı sıralı akış aç, yaz ve kapat
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Eş tarafı yeniden derlemeyi sür, tam blokları çıkar
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` bir oturum oluşturur; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` bağlantı durumunu sorgular.

Veri girişi `on_datagram(path_id, &[u8], now)` ve sıfır kopyalı `on_datagram_bytes(path_id, Bytes, now)` şeklindedir; dönüş değeri tüketilen bayt sayısıdır. Veri çıkışı `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` ile sağlanır ya da `TxSink`'in `poll_transmit_into` yöntemiyle çağıran tarafın tampon havuzuna yerinde yazılır. `next_timer(now)` bir sonraki sürücü anını döndürür.

Akış arayüzü: `open_stream(class, ordered)` bir akış oluşturur; `queue_send` / `queue_send_or_return` yazar; `finish_stream` gönderimi bitirir; `poll_chunk`, `Chunk { stream, data, fin }` çıkarır; `set_stream_class`, etkin bir akışta kanalı yerinde değiştirir.

Oturum düzeyi güvenilir olmayan veri gramları `max_datagram_payload`, `queue_datagram` ve `poll_datagram` ile işlenir.

### Yol Yönetimi

`add_path` / `add_path_with_caps` / `add_path_with_meta` yol ekler ve yol numarasını döndürür. `add_path_with_meta`, adres ailesine göre başlangıç MTU'sunu ve keşif üst sınırını seçer: IPv4 1340 bayttan başlar, üst sınır 1472; IPv6 1200 bayttan başlar, üst sınır 1452; devasa çerçeveye 8972'ye kadar çıkılabilir. `MAY_FRAGMENT` işaretliyse yukarı yönlü keşif atlanır; parçalamayı destekliyorsa `on_path_emsgsize` sıfır RTT ile üst sınırı daraltır, ardından bölgeye göre ve erken durdurma adımlarıyla yukarı keşif yapılır. Küçük paketler normal geçerken büyük paketler ardışık olarak kaybolursa kara delik belirlenir; 1200'e düşürülüp 3, 8, 15, 30 sn geri çekilme süreleriyle yeniden keşif yapılır.

- `add_path_at`, yeni bağlantıyla emekli slotu yerinde devralır; hat paket numarası durumunu korur.
- `retire_path` / `retire_stale_path` belirli ya da uzun süre yanıt vermeyen yolu emekli eder; `free_path_slot_cnt` geri alınabilir slotları sorgular.
- `rebind_path`, adres değiştiğinde eşe yeniden bağlar; `find_rebind_path` yeniden bağlanabilir yolu bulur.
- `on_path_lost` yolu kayıp olarak işaretler; `drain_path`, yoldaki paketleri boşalttıktan sonra kapatır.
- `register_peer_addr` / `is_known_peer` kabul edilebilir eş adreslerini yönetir; `observed_addr` / `announce_observed_addr` NAT gözlem adreslerini işler.

### Akış, Tıkanıklık ve Veri Gramları

`StreamClass` şunlara ayrılır: `Control` (işaret ve katalog), `Highspeed` (ön plan toplu) ve `Smooth` (arka plan ve düşük gecikme); zamanlama sırası `Control > Highspeed > Smooth` şeklindedir, `Smooth` için açlık koruması alt sınırı ayrılmıştır. `set_congestion_mode(mode, now)`, tüm güvenilir olmayan yollarda `mpath-cc` modunu değiştirir.

`PathState` şu değerlere sahiptir: `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live`, trafiği hâlâ taşıyıp taşıyamayacağını belirtir. `CloseReason`, normal kapatma, zaman aşımı, meşgul, protokol hatası, reddetme, sürüm uyumsuzluğu ve oturum uyumsuzluğu gibi durumları ayırt eder.

### Gözlemlenebilirlik

`stats()`, bir `SessionStats` döndürür; durum, oturum numarası, yol sayısı, aktif yol sayısı, pencere ve yolda bayt, teslim hızı ve pacing hızı, en düşük `srtt`, en yüksek kuyruk gecikmesi, en kötü paket kaybı oranı, yeniden gönderilen paket sayısı, alıcı tampon ve gönderi kuyruğu içerir.

`path_stat_into(&mut Vec<PathStat>)`, yol başına anlık görüntüyü doldurur; alanlar `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` içerir. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` tekil sorgu sağlar.

### Hat Formatı ve FEC

`wire` modülü 11 baytlık paket başlığı, birleştirilebilir çerçeveler, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` ve `PacketKind` gibi türleri dışa aktarır; veri paketi, oturumdan bağımsız olarak oluşturulabilir veya denetlenebilir.

`fec` modülü `FecEncoder`, `FecDecoder` ve `FecParityFrame` dışa aktarır; oturum dışında gruplama ileri hatalı düzeltme sağlar. `MpConfig`'ın `fec_group_len` ve `fec_parity_cnt` alanları, oturum içi varsayılan oranları kontrol eder.

### Yapılandırma

| Alan                               | Varsayılan     | Anlam                                  |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | Başlangıç ve üst MTU                   |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | Oturum penceresi                       |
| `path_max`                         | 32             | Yol üst sınırı                         |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | Gecikmeli ve azaltılmış onay           |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | Yaşam koruması ve boşta zaman aşımı    |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC grup ve doğrulama paketi sayısı    |
| `cc`                               | Varsayılan     | Yol tıkanıklık kontrolü yapılandırması |

## Performans Değerlendirmesi Ayrıntıları

${ ./bench/detail.md }
