# İkitərəfli ictimai ünvan və şəbəkə topologiyasının zondlanması

`mpath-pubip` çoxyollu NAT deşməsi üçün asinxron ikitərəfli ictimai IPv4 / IPv6 zondlaması, çoxmənbəli STUN davranış təsnifatı, BitTorrent IPv6 Mainline DHT soyuq başlatması və platformalararası əlaqə kəsilməsindən sonra yenidən qoşulma monitorinqi təqdim edir.

O, fiziki şəbəkə interfeysinin ictimai ünvanını, overlay şəbəkəsinin virtual ünvanını və lokal şəbəkənin özəl ünvanını ayırır: ictimai ünvan aşkarlanması müxtəlif ASN-lərə malik bir neçə təchizatçı tərəfindən kvorum konsensusu ilə səsvermə yolu ilə həyata keçirilir ki, tək bir qovşağın saxtakarlıq etməsi istisna olunsun; overlay şəbəkəsi Tailscale / WireGuard / ZeroTier-i avtomatik tanıyır və `docker`, `clash` ilə `198.18.0.0/15`-i istisna edir.

## İstifadə və interfeyslər

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Arxa planda ictimai ünvan və sistem şəbəkəsi dəyişikliklərinin monitorinqi xidmətini işə sal
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // İlk ikitərəfli STUN və BT DHT zondlamasının kvorum konsensusuna çatmasını gözlə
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

`hio` hadisə dövründə işləyən ikitərəfli zondlama və canlılıq saxlama xidməti:

- IPv4 və IPv6 ayrı-ayrılıqda paralel zondlanır, bir yığın əlçatan olmadıqda biri digərini bloklamır;
- EWMA RTT və eksponensial soyutma əsasında hedcinq yarış mexanizmi, təchizatçı qrupları üzrə səsvermə aparır (`ConsensusTally`);
- `PlatformNetMonitor` ilə inteqrasiya olunur (Linux `AF_NETLINK`, macOS `PF_ROUTE` və platformalararası sorğu ehtiyatı), şəbəkə interfeysi və ya marşrut dəyişdikdən sonra debounce pəncərəsi vasitəsilə yenilənmə tetiklənir.

### `DhtProber` və güzgü soyuq başlatması

[mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) vasitəsilə əvvəlcə Alibaba, Tencent və digər DoH xidmətlərində BitTorrent kök qovşaqlarının AAAA qeydləri sorğulanır və `"want": ["n4", "n6"]` olan BEP 32 / BEP 42 sorğuları göndərilir. Zərurət olduqda Tsinghua TUNA və USTC güzgülərindən Ubuntu-nun rəsmi `.torrent` faylları götürülür və IPv6 Tracker ilə BT `PORT` mesajları vasitəsilə yerli aşağı gecikməli DHT şəbəkəsi soyuq başladılır.

### Snapshot oxunması və nüvələr arası kopyalama

`current` thread-local, sıfır ayırma ilə ən son snapshot oxunmasını təmin edir.

`replica_channel()` SPSC kanalı yaradır; `add_replica_tx(tx)` göndərici tərəfi xidmətə qoşur və dərhal cari snapshot-ın bir nüsxəsini göndərir. `spawn_replica_listener(rx)` worker nüvəsində güzgü dinləyicisini işə salır və qarşılıqlı kilid və ya atomik dəyişənlərdən asılı olmadan ictimai ünvan qovşaqlarını paylaşmağa imkan verir.

`trigger_refresh()` arxa plandan dərhal bir dəfə zondlama başlatmasını tələb edir.

## Xüsusiyyət açarları

Standart olaraq ağır asılılıqlar aktivləşdirilmir, buna görə `bbb` və əsas `msync` TLS-siz ölçüdə qalır:

- `doh`: RFC 8484 DoH həlli, [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) və `hio`-nun TLS/sorğu yığınını əlavə edir;
- `dht`: BitTorrent Mainline DHT kodlaşdırma/dekodlaşdırma, `doh` ilə birlikdə onlayn zondlamağa imkan verir;
- `mirror`: IPv6 DHT güzgüsünün soyuq başlatması, `doh` və `dht`-ni də əhatə edir;
- `netmon`: Linux `AF_NETLINK` / macOS `PF_ROUTE` yerli şəbəkə hadisələrinin monitorinqi, aktivləşdirilmədikdə sorğu üsuluna keçir;
- `full`: Yuxarıdakıların hamısı.

STUN əksi, yerli şəbəkə adapterlərinin skanlanması, konsensus səsverməsi və konfiqurasiya növləri həmişə əlçatandır.
