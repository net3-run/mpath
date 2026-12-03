# Çok kaynaklı DoH özyinelemeli çözümleme

`mpath-doh`, [hio](https://atomgit.com/net3/hio) tek çekirdekli, tamamlanma tabanlı asenkron çalışma zamanı üzerinde bir RFC 8484 DoH çözümleyicisi uygular. Başlangıçta Çin'deki (Alibaba, Tencent, 360) ve uluslararası (Cloudflare, Google, Quad9) şifreli düğümlerin önyükleme IP'leri yerleşik olarak bulunur; düz metin DNS'e gerek kalmadan eşzamanlı yarıştırma yoluyla çözümleme yapılabilir.

Kullanılabilirlik ve gecikme; dahili olarak uyarlanabilir yedek istek zamanlaması, TTL'ye bağlı önbellek ve zehirlenme filtrelemesiyle güvence altına alınır. Uçtan uca tüm süreçte `Arc`, kilit veya atomik işlem kullanılmaz.

## Kullanım ve arayüzler

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // Çin içi ve uluslararası DoH düğümlerinin statik IP'leri yerleşik olan çok kaynaklı yarıştırmalı çözümleyici oluştur
    let resolver = DohResolver::new(DohCfg::default());
    // AAAA ve A kayıtlarını eşzamanlı olarak çözümle ve zehirlenmiş veya genel ağa ait olmayan adresleri otomatik olarak filtrele
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### Çözümleyici oluşturma

`DohResolver::new`, `DohCfg` temelinde iş parçacığına özel bir çözümleyici oluşturur. Her üst akışa bağımsız bir önyükleme IP beyaz listesi bağlanır; varsayılan olarak Çin içi düğümlere öncelik verilir ve düğümler birden fazla operatöre göre gruplandırılıp karıştırılır.

### Çözümleme yöntemleri

`resolve_a`, `resolve_aaaa`, `resolve_txt` ve `resolve_dual` yöntemlerinin tümü eşzamanlı yedek isteklerle yarıştırma yapar. `NxDomain` yanıtı alındığında yetkili olumsuz yanıt semantiği korunur; `resolve_dual`, AAAA ve A sorgularını aynı anda göndererek çift yığınlı bağlantılarda ilk paketle bağlantı kurma gecikmesini azaltır.

### Yanıt filtreleme

`is_sane_dns_ip`, yanıttaki adresin küresel olarak yönlendirilebilir genel IP aralıklarından birinde olup olmadığını doğrular; özel ağ segmentlerini, CGNAT'ı (`100.64.0.0/10`), Fake-IP'yi, Teredo'yu ve DNS zehirlenmesinde sık görülen kara delik IP'lerini engeller.
