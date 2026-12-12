# Çok Yönlü Çok Taşıyıcılı Aktarım Mimarisi

`mpath`, yüksek gecikme, yüksek paket kaybı ve sınırlı işlem gücüne sahip platformlar arası düğümler için tasarlanmış bağımsız çok yönlü aktarım protokol yığınıdır. `hio` tabanlı tamamlama/hazırlık birleşik asenkron sürüş ve sıfır kopya tampon havuzu kullanır; kontrol düzlem bağlantısını, NAT delme işlemlerini, çok taşıyıcılı alım-verimi ve akış bazlı darboğaz kontrolünü modüle edilebilir crate ailesi olarak ayrıştırır.

## Modül Sınırları ve Bağımlılık Topolojisi

```mermaid
flowchart TD
  App["Üst Düzey Uygulama veya Sanal Ağ"] --> Boot["mpath-boot (Çift Yığın 4 Kanal Delme, STUN, TCP Eşzamanlı Açma ve Yeniden Kullanım Başlatma)"]
  Msync["msync (Çok Yönlü İkremlenmiş Senkronizasyon Motoru ve Komut Satırı)"] --> Boot
  Bbb["bbb (Platformlar Arası Çok Yönlü Zayıf Ağ Ucu, Yerel Tahmin ve Fark Edilmez Yeniden Bağlanma)"] --> Boot
  Bbb --> BbbTerm["bbb-term (Saf Durum Makinesi VT Ayrıştırma, Farklılık Senkronizasyonu ve Yerel Tahmin)"]
  Boot --> Hio["mpath-hio (hio Sıfır Kopya Çalışma Zamanı, UDP/TCP Taşıyıcı ve Montaj Katmanı)"]
  Boot --> Obfs["mpath-obfs (ihash Tabanlı Akış Karıştırma ve O(1) Oturum Ayırma)"]
  Boot --> Punch["mpath-punch (Çift Yığın Delme Stratejisi, DualStackProfile ve Koordinatör)"]
  Boot --> PubIp["mpath-pubip (Çift Yığın Halka İnternet Keşfi, BT IPv6 DHT ve Ağ İzleme)"]
  Boot --> Ssh["mpath-ssh (Yerel hio SSHv2 Kontrol Kanalı)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (Çok Kaynaklı DoH Çözümleme ve Zehirleme Filtrelemesi)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O Çok Yönlü Durum Makinesi)"]
  Hio --> Ctl["mpath-ctl (Kontrol Başlatma ve Birleşik Sinyalizasyon)"]
  Hio --> Punch
  Hio --> Link["mpath-link (Bağlantı Adresi ve AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion ve Çok Stratejili Statik Enumerasyon)"]

  Sim["mpath-sim (publish=false Ayrık Ağ Simülasyonu ve Yeniden Kullanım Rölesi)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## Kontrol Katmanı Koordinasyonu ve Delme Akışı

`mpath-ctl` yalnızca `mpath-codec` ve `thiserror` bağımlılığına sahiptir; NAT sınıflandırması, delme stratejisi veya veri düzlemiyle kilitlenmemiştir. Çeşitli sinyalizasyonlar, birleşik mesaj zarfı `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` üzerinden yalıtılmış yönlendirme alanında izole edilir:

- `0x0000..=0x00FF`: Oturum başlatma ve çok yönlü meta bilgi müzakeresi
- `0x0100..=0x01FF`: Delme yetenek profili değişimi ve çift taraflı çarpışma önleme koordinasyonu
- `0x0200..=0x02FF`: Cone UDP çok portlu işbirlikçi delme sinyalizasyonu
- `0x0300..=0x03FF`: Simetrik NAT port tahmini ve taranma delme sinyalizasyonu
- `0x0400..=0x04FF`: TCP eşzamanlı açma koordinasyon sinyalizasyonu
- `0x8000..=0xFFFF`: Üst düzey iş uygulamaları için özel kontrol genişletmesi

```mermaid
sequenceDiagram
  participant A as Düğüm A (mpath-hio / Simülasyon)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as Düğüm B

  A->>Ctl: Kontrol kanalı başlatma (SSH stdio / Röle / Doğrudan)
  Ctl-->>B: Çift yönlü güvenilir kontrol kanalı kurma
  Note over A,B: Alt sınır yolu hazır, RelayLink ile sıfır bekleme oturum başlatılabilir

  par Aşama Bir: Profil değişimi ve rol hakemliği (0x0100)
    A->>B: PunchProfile (NatType, aday adresler, local_nonce)
    B->>A: PunchProfile (NatType, aday adresler, remote_nonce)
  end
  Note over A,B: Her iki taraf delme başlattığında, local_nonce > remote_nonce ile durumsuz çarpışma önleme çözülür

  alt Doğrudan bağlantı koşulları sağlanırsa
    Note over A,B: 9x9 NAT matrisine göre strateji seçimi (0x0200 Cone / 0x0300 Sim / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate eşzamanlı zamanlanmış sinyalizasyon
    B-->>A: PunchStrategy::respond yanıt ve yerel soket bağlama
    A<-->B: Aynı handle üzerinde eşzamanlı keşif ve PunchPacket doğrulama
    Note over A,B: Sıfır fd geçişiyle Vec<PunchedPath> mpath-core çok yönlü toplamasına devredilir
  else Simetrik duvar engeli veya yol zaman aşımı geri çekilme
    Note over A,B: Geri çekilme ve kara liste korumasına geçilir, RelayLink alt sınır yolu korunur
  end
```

## Asenkron ve Sıfır Kopya Tasarımı

- Tamamlama tabanlı mülkiyet aktarımı: `AsyncLink<B: OwnedBuf>`, `send_to(dst, buf)` ve `recv_from(buf)` ile tampon mülkiyetini orijinal yoldan geri aktarır; `SlabPage` ve `LocalSlabPool` ile kararlı durumda sıfır yığın dağıtımı gerçekleştirir. Linux'ta `UDP_SEGMENT` toplu işleme otomatik etkinleştirilir, Windows ve macOS'te kesintisiz çalışır.
- Kontrol düzlemi ile veri düzlemi ayrıştırılmıştır: `ControlBootstrap` ve `ControlChannel` yalnızca başlangıç sinyalizasyon bağlantısı ve bağımlılıksız mesaj dağıtımından sorumludur; SSH stdio, röle, özel aktarım veya doğrudan başlatma senaryolarına uyum sağlar.
- Simetrik modüle edilebilir delme: `PunchStrategy<B, H>`, aktif uç `initiate` ile pasif uç `respond`'u birleşik biçimde sarmalar; Cone, Sym (EasyTier 84/25 soket dizi ve tam döngü LCG port enjeksiyonu dahil) ve TCP eşzamanlı açma stratejileri `mpath-punch` içinde birleştirilmiştir. `DualStackProfile`, halka IPv4, halka IPv6, örtü ağı/yerel IPv4 (Tailscale / LAN) ve örtü ağı IPv6 olmak üzere dört bağımsız kanalı eşzamanlı paralel yarıştırmakta olup ilk isabet oturumu başlatır, kalan kanallar `HioMpPathAdder` üzerinden çevrimiçi sıcak toplama ile birleştirilir. Yol MTU'su IPv4 `1340->1472 B` ile IPv6/örtü ağı `1200->1452 B` aile ayrımlı keşif kullanır; `dont_frag_ok` koruması, `EMSGSIZE` sıfır RTT üst sınır daraltma ve karışık akış kara delik tespiti gereksinime göre kademeli yeniden keşfe bağlanır.
- Asenkron engelsiz çok yönlülük ve akış bazlı darboğaz zamanlaması: Her tıkanan yol bağımsız TX görevi tarafından asenkron boşaltılır, yavaş yol başta kuyruk tıkanması giderilir. `StreamClass`, yüksek verim ve istek anında görüntü akışlarına `Highspeed` (gecikme gradyanı ile rastgele paket kaybı ayrıştırma, trTCM hız sınırı uyarlanabilir yeniden keşif kilidi açma) atar; arka plan senkronizasyon akışlarına `Smooth` atar ve ECF/BLEST heterojen RTT zamanlamasıyla halka internet ile düşük gecikme tünel karışık çalışmasının yeniden dizilme tıkanması tetiklemesini önler. `RELIABLE_STREAM` ilan edilen TCP alt yollar, paket düzeyi yeniden iletim ve ikincil darboğaz kontrolünü atlar.

## Ağ Simülasyonu Seçimi ve Yerleşik Çerçeve

Rust'ta yaygın ağ simülasyonu seçenekleri karşılaştırması aşağıdadır:

| Seçenek                  | Çalışma Mekanizması                                                         | Uygulama Katmanı                                     | `hio` ve aktarım durum makinesiyle uyum                                                                                                                         |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | Deterministik sanal saat ve birleştirilebilir kuyruk                        | UDP / QUIC protokol yığını                           | Yaklaşım en yakın, ancak `AsyncLink<OwnedBuf>` ve çok yönlü NAT matrisiyle yerel uyumsuz                                                                        |
| `turmoil`                | `tokio::net`'i keserek gecikme ve paket kaybı enjeksiyonu                   | Tokio dağıtık servisleri                             | `tokio`'ya bağlı, sans-I/O ve `hio` için uygun değil                                                                                                            |
| `madsim`                 | Tokio çalışma zamanını değiştirir ve saati ile rastgele kaynağı ele geçirir | Tokio kümesi deterministik testi                     | `tokio`'ya sıkı bağlı, ağır çalışma zamanı kilitlenmesi getirir                                                                                                 |
| `Linkem`                 | Linux `netns` ve çekirdek `netem` sanal ağ arayüzü                          | Linux gerçek ikili kara kutu yük testi               | Linux root yetkisi gerektirir, macOS'te yerel milisaniye düzeyinde yeniden üretilemez                                                                           |
| [mpath-sim](./mpath-sim) | Deterministik ayrık olay saati, `LinkProfile` ve 9 durumlu sanal NAT        | Protokol çekirdeği, delme makinesi ve `hio` sürücüsü | Sıfır dış çalışma zamanı bağımlılığı, 10 sn içinde milisaniye düzeyinde geniş alan ağı paket kaybı, ISP belirteç kovası hız sınırı ve NAT delme yeniden üretimi |

Simülasyon paketi `Cargo.toml` içinde `publish = false` olarak ayarlanmıştır; sorunlar öncelikli olarak [mpath-sim](./mpath-sim) içinde çevrimdışı yeniden üretimi ve düzeltilmesiyle ele alınır, ardından çok düğümlü halka internet saha testi yapılır.

## Modül Listesi

Çalışma alanı 17 yüksek iç tutarlı paketten oluşur; tümünde sıfır `Arc` / `Mutex` / atomik değişken ve tüm `ihash` statik geçiş kapısı etkinleştirilmiştir:

### Temel Arayüz ve Protokol Katmanı

- [mpath-codec](./mpath-codec): İkili kodlama/çözme, `Reader`, `Writer`, `Encode` ve `Decode` tanımlar.
- [mpath-link](./mpath-link): Çalışma zamanı kilitlenmesiz bağlantı adresi ve yetenek biti modeli, sıfır kopya asenkron `AsyncLink<B: OwnedBuf>` tanımlar.
- [mpath-ctl](./mpath-ctl): Ayrıştırılmış kontrol düzlem bağlantısı ve sinyalizasyon kanalı soyutlaması, `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` ve bölgeye ayrılmış `ControlMsg` tanımlar.
- [mpath-doh](./mpath-doh): `hio` tabanlı çok kaynaklı RFC 8484 DoH çözümleyici, yerel ve uluslararası yönlendirme IP beyaz listesi, hedge yarışması ve zehirleme filtrelemesi içerir.
- [mpath-nat](./mpath-nat): 9 durumlu `NatType` modeli, RFC 5389 STUN kodlama/çözme, `NatClassifier` ve NAT-PMP (RFC 6886) / PCP (RFC 6887) durumsuz kodlama/çözme.
- [mpath-pubip](./mpath-pubip): Çift yığın halka IPv4 / IPv6 keşfi, örtü ağı (Tailscale/WireGuard) adresi izole çıkarma, BT IPv6 Mainline DHT (BEP 32 / BEP 42) ve üniversite ayna soğuk başlatma, platformlar arası bağlantı kesme olayı izleme ve çekirdekler arası SPSC önbellek.
- [mpath-obfs](./mpath-obfs): Hızlı `ihash` karıştırma başlığı (20 bayt) ve tek geçiş donanım `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 bayt) destekler; `O(1)` oturum ayırma ve `2048` bit kayan pencere yeniden oynatma koruması birleştirilir.

### Darboğaz Kontrolü, Çekirdek, Delme ve Çalışma Zamanı Katmanı

- [mpath-cc](./mpath-cc): Çok stratejili statik enumerasyon darboğaz kontrol motoru (`Congestion`, paylaşılan `CoreState`'ı taşır; `Highspeed`, `Smooth`, `Balanced`, `Fixed` stratejileri ve sıcak değiştirme içerir).
- [mpath-core](./mpath-core): Saf sans-I/O çok yönlü ARQ durum makinesi; bağımsız paket numarası alanı, `FlightRing` sabit uzunluklu halka yolda izleme, kayan bit haritası `RecvBitmap`, yol arası 64-bit `SNACK`, `ACK_FREQUENCY` frekans düşürme, `SkipSeq` emekliye ayırma, `RELIABLE_STREAM` baypas, mikro yedekli son paket klonlama ve `on_datagram_bytes` sıfır kopya alım yolu sağlar.
- [mpath-punch](./mpath-punch): Çift yığın eşzamanlı delme koordinasyonu ve çok stratejili uygulama; `DualStackProfile`, `PunchCoordinator` ve Cone UDP (`0x0200`), simetrik NAT tahminli tarama (`0x0300`), TCP eşzamanlı açma (`0x0400`) stratejileri dahildir.
- [mpath-hio](./mpath-hio): `hio` tabanlı çekirdek başına sıfır kopya asenkron çalışma zamanı ve aktarım taşıyıcısı; `SlabPage`, `LocalSlabPool`, toplu alım-verim ve `UDP_SEGMENT` / `ECN_ECT0` dışa aktarma, 4 kademeli bit haritası `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dinamik sıcak yol ekleme ve ölü yol yuvası geri kazanımı ile `MpShardHandle` sağlar.
- [mpath-boot](./mpath-boot): Yeniden kullanılabilir çift yığın 4 kanal delme, UDP yarışması, TCP eşzamanlı açma, sıcak birleştirme ve gezinme başlatma katmanı; `msync` ve `bbb` gibi üst düzey araçların doğrudan erişimine sunulur.
- [mpath-ssh](./mpath-ssh): `hio` üzerinde yerel olarak uygulanan asenkron bir SSHv2 kontrol düzlemi kanalı; harici bir `ssh` süreci başlatmaya gerek kalmadan standart akışlar üzerinden `ControlMsg` taşır.

### Uygulama Ucu, Senkronizasyon Motoru ve Simülasyon Paketi

- [bbb-term](./bbb-term): Çalışma zamanı bağımlılıksız uç durum makinesi (VT ayrıştırıcı, Screen ızgara farklılık hesaplama, ANSI artımlı görüntüleme ve yerel varsayımlı yankılama motoru).
- [bbb](./bbb): Platformlar arası çok yönlü zayıf ağ etkileşimli uç ve satır başına komut yürütme aracı; `mpath-boot` tüm kanal delme, `bbb-term` tahmine dayalı yankılama ve kesintisiz otomatik yeniden bağlanmayı birleştirir.
- [msync](./msync): FastCDC bölütleme, aralık özeti karşılaştırma, sıfır RTT artımlı doğrudan itiş, `Rc<[ChunkMeta]>` ve çekirdek başına SPSC `ComputePool`, uyarlanabilir `zstd` saydam aktarım, SSH kontrol başlatma, işletim sistemi rastgele sabit çok port havuzu ve ayrıştırılmış UDP/TCP eşzamanlılığı ile çok yönlü yüksek hızda artımlı senkronizasyon motoru.
- [mpath-sim](./mpath-sim): Deterministik ayrık olay ağı simülasyonu, ISP belirteç kovası hız sınırı, `ChannelData` yeniden kullanım rölesi `RelayLink`, 9 durumlu sanal NAT ve uçtan uca arıza enjeksiyonu ile NAT delme test paketi (`publish = false`).
