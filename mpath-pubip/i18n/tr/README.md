# Çift yığınlı genel ağ adresi ve ağ topolojisi algılama

`mpath-pubip`, çok yollu NAT delme için asenkron çift yığınlı genel ağ IPv4 / IPv6 algılaması, çok kaynaklı STUN davranış sınıflandırması, BitTorrent IPv6 Mainline DHT soğuk başlatması ve platformlar arası bağlantı kesintisi yeniden bağlanma dinlemesi sağlar.

Fiziksel ağ arayüzü genel ağ adreslerini, kapsama ağı sanal adreslerini ve yerel ağ özel adreslerini birbirinden ayırır: Genel ağ keşfi, birden fazla farklı ASN'ye sahip sağlayıcılar tarafından çoğunluk oylamasıyla gerçekleştirilir, böylece tek bir düğümün sahtecilik yapması engellenir; kapsama ağı Tailscale / WireGuard / ZeroTier'i otomatik olarak tanır ve `docker`, `clash` ile `198.18.0.0/15` adres aralığını hariç tutar.

## Kullanım ve arayüzler

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Arka planda genel ağ adresi ve sistem ağ değişikliklerini dinleme hizmetini başlat
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // İlk çift yığınlı STUN ve BT DHT algılamasının çoğunluk konsensüsüne ulaşmasını bekle
    let snap = svc.wait_ready(Duration::from_secs(3)).await?;
    println!(
      "v4={:?} ({:?}) v6={:?} ({:?})",
      snap.v4, snap.nat_v4, snap.v6, snap.nat_v6
    );
    clear_default();
    OK
  })
}
```

### `PubIpService`

`hio` olay döngüsünde çalışan çift yığınlı algılama ve canlı tutma hizmeti:

- IPv4 ve IPv6 için ayrı ayrı eşzamanlı algılama yapılır, tek bir yığın kullanılamaz durumdayken birbirini engellemez;
- EWMA RTT ve üssel soğutma tabanlı karşı yarışma mekanizması, sağlayıcı gruplarına göre oylama yapar (`ConsensusTally`);
- `PlatformNetMonitor` (Linux `AF_NETLINK`, macOS `PF_ROUTE` ve platformlar arası anketleme geri dönüşü) entegrasyonu ile ağ arayüzü veya yönlendirme değişiklikleri ardından debounce penceresi tetikleyerek yenileme gerçekleştirir.

### `DhtProber` ve yansıma soğuk başlatması

[mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) aracılığıyla öncelikli olarak Alibaba, Tencent gibi DoH sunucularından BitTorrent kök düğüm AAAA kayıtları sorgulanır ve `"want": ["n4", "n6"]` içeren BEP 32 / BEP 42 istekleri gönderilir. Gerekli olduğunda Tsinghua TUNA ve USTC yansılarının resmi Ubuntu `.torrent` dosyaları çekilir, IPv6 Tracker ve BT `PORT` mesajları aracılığıyla yerel düşük gecikmeli DHT ağı soğuk başlatılır.

### Anlık görüntü okuma ve çekirdekler arası kopyalama

`current`, iş parçacığına özel, sıfır bellek tahsisli en son anlık görüntüyü okuma imkânı sunar.

`replica_channel()` bir SPSC kanalı oluşturur; `add_replica_tx(tx)` göndericiyi hizmete bağlar ve anında mevcut bir anlık görüntü kopyası yollar. `spawn_replica_listener(rx)` işçi çekirdeğinde bir yansıma dinleyicisi başlatır, genel ağ uç noktalarını kilit veya atomik değişken gerektirmeden paylaşmayı sağlar.

`trigger_refresh()` arka planda derhal bir algılama işlemi başlatılmasını talep eder.

## Özellik anahtarları

Ağır bağımlılıklar varsayılan olarak etkinleştirilmez, bu nedenle `bbb` ve çekirdek `msync` TLS'siz boyutunu korur:

- `doh`: RFC 8484 DoH çözümlemesi, [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) ve `hio`'nun TLS/istemci yığınını dahil eder;
- `dht`: BitTorrent Mainline DHT kodlama/çözme, `doh` ile birlikte çevrimiçi algılama yapabilir;
- `mirror`: IPv6 DHT yansıma soğuk başlatması, `doh` ve `dht` özelliklerini de içerir;
- `netmon`: Linux `AF_NETLINK` / macOS `PF_ROUTE` yerel ağ olayı dinlemesi, etkinleştirilmediğinde anketleme yöntemine geri döner;
- `full`: Yukarıdakilerin tümü.

STUN yansıması, yerel ağ kartı taraması, konsensüs oylaması ve yapılandırma türleri her zaman kullanılabilirdir.
