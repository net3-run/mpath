# Çok yollu tıkanıklık kontrolü

Her mantıksal yol için G/Ç, bellek ayırma ve trait nesnesi içermeyen tıkanıklık kontrolü sağlar: onay, paket kaybı ve zaman aşımı örneklerini girdi olarak alır; pencere, pacing ve gönderim kararları üretir. Zaman, çağıran tarafından `Instant` olarak verilir; denetleyici zamanlayıcı başlatmaz.

Aynı bağlantıdaki birden çok yolun her biri bağımsız bir örnek tutar. Dört algoritma `match` ile statik olarak dağıtılır; çalışma sırasında yerinde değiştirilebilir ve pencere, RTT, aktarımdaki baytlar ile pacing durumu devralınır.

## Performans karşılaştırması

${ ./bench/overview.md }

## Kullanım ve arayüzler

```rust
//! Onay ve kayıp örneklerinin iletilmesini, gönderim kararlarının kullanılmasını ve tıkanıklık kontrol modunun yerinde değiştirilmesini gösterir.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Aktarım katmanı bir yol onayı örneği bildirir
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Zamanlayıcı, şu anda gönderim yapılıp yapılamayacağını ve tek partideki ani gönderim üst sınırını sorgular
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Çalışma sırasında modu yerinde değiştirir; pencere, RTT, aktarımdaki baytlar ve pacing durumu korunur
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Paket kaybı olayı, Balanced penceresinin geri çekilmesine neden olur
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Yeniden mod değiştirildiğinde, yeniden yavaş başlatmak yerine küçültülmüş pencere devralınır
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Oluşturma ve mod değiştirme

`Congestion::new(mode, cfg, now)` belirtilen modda bir denetleyici oluşturur; `with_default(cfg, now)` `Highspeed` kullanır; `new_with_tuning` ayrıca yüksek hız altyapısının parametrelerini belirtir; `from_core` mevcut bir `CoreState` üzerinden geri yükler.

`switch_mode(mode, now)` algoritmayı yerinde değiştirir ve eski modu, yeni modu ile devralınan `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` değerlerini içeren `SwitchEvent` döndürür.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core`, iç durumu sorgulamak veya taşımak için kullanılır.

### Olay girdileri

`AckSample` alanları `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` ve `delivered_time` alanlarını içerir; `ack_delay` kuyruk gecikmesinden düşülür. `on_ack` tek bir onay iletir; `on_ack_with` / `on_ack_rate` ek hız örnekleriyle birlikte kullanılabilir.

`LossSample` öğesinin `persistent` alanı, bir kurtarma turu sonrasında sorunun hâlâ giderilmediğini belirtir. `on_loss` paket kaybını iletir; `on_loss_detail(sample, repeat_loss)`, `repeat_loss` ile yeniden iletilen paketin tekrar kaybolduğunu (LADR) işaretler. Kurtarma soğuma süresi içindeki yinelenen kayıplar pencereyi tekrar küçültmez.

`on_timeout(now)` aktarımdaki baytları temizler, pencereyi alt sınıra düşürür ve yoklamayı yeniden başlatır. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` ECN tıkanıklık işaretlerini işler; `refund_spurious_loss(byte)` hatalı kayıp değerlendirmesindeki baytları iade eder.

### Gönderim kaydı ve sorgular

`on_sent(byte)` ağ kartına teslim edilen bayt sayısını kaydeder; `on_sent_at(byte, now)`, pacing hesaplamasında kullanılmak üzere gönderim zamanını da kaydeder; `on_overhead_at` başlık ek yükü dahil gönderim miktarını kaydeder.

`decision(now)` `SendDecision` döndürür:

- `can_send`: Aktarımdaki baytların pencereden küçük olup olmadığı.
- `pacing_delay`: Bir sonraki pacing zaman penceresinin açılmasına kadar beklenmesi gereken süre.
- `cwnd`, `inflight`: Geçerli pencere ve aktarımdaki baytlar.
- `burst_byte_max`: Tek ani gönderim üst sınırı; `min(yapılandırma üst sınırı, cwnd)` olarak alınır. `Smooth` bunu ayrıca 8 KiB'ye düşürür. Çağıran taraf yine de yol MTU'su ve gönderim kuyruğundaki boş alanla karşılaştırarak en küçük değeri almalıdır.

`pto()` yeniden iletim zaman aşımı tahminini döndürür; örnek yoksa bir saniyedir. `pacing_wait_for(byte, now)` belirtilen bayt sayısını göndermek için beklenmesi gereken süreyi döndürür.

`snapshot()`; `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` ve `state` içeren `CongestionSnapshot` döndürür. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` hızlı erişim sağlar.

### Modlar

| Mod         | Yaklaşım                                                                                                               | Kullanım                                 |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Bant genişliği ve minimum RTT'yi tahmin eder, ProbeBw döngüsü uygular ve ProbeRtt ile pencere küçültme yoklaması yapar | Büyük dosyalar, yedekleme                |
| `Smooth`    | Kuyruk gecikmesini hedef değere yaklaştırır, taban RTT'yi periyodik olarak yeniler                                     | Arka plan güncellemeleri, video, oyunlar |
| `Balanced`  | Yavaş başlatma, kübik büyüme, RFC 9438 kayıp geri çekilmesi (beta = 0.7) ve kurtarma soğuma süresi                     | Varsayılan genel amaçlı kullanım         |
| `Fixed`     | Sabit pencere ve sabit pacing hızı                                                                                     | Kısıtlı hatlar, deterministik testler    |

`Highspeed`, pacing'i teslimat bant genişliği, kuyruk gecikmesi gradyanı ve kayıp eğimine göre ayarlar. Kuyruk gecikmesi 10 ms'nin altındaysa ve artmıyorsa kayıplar rastgele paket kaybı olarak değerlendirilir: pencere değiştirilmez, pacing `bant genişliği / (1 - kayıp oranı)` değerine kadar telafi edilir ve üst sınır +%25'tir; gerçek kayıplar seçici yeniden iletimle karşılanır. ISS'nin token bucket ile hız kırpması algılandığında ölçülen hız kilitlenir; hız sınırlaması kaldırıldığında `2x → 4x → 8x` basamaklarıyla yoklama yapılır.

`Smooth` için kuyruk gecikmesi `rtt - min_rtt - ack_delay` şeklindedir; hedef aşılmadığında ve kayıplar kötüleşmediğinde yarıya indirme atlanır. Taban RTT, 60 saniyelik pencereden sonra yenilenir. Tek ani gönderim üst sınırı 8 KiB olarak sabittir.

`Fixed`, onayların ve kayıpların pencere üzerindeki etkisini yok sayar ve yalnızca istatistikleri günceller. Yeni oluşturulan örnekler yapılandırmadaki sabit hızı kullanır; çalışma sırasında bu moda geçildiğinde geçerli pacing hızı korunur.

### Yapılandırma

| Alan                 | Varsayılan  | Anlamı                                       |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bayt | Başlangıç penceresi                          |
| `min_cwnd`           | 2 400 bayt  | Pencere alt sınırı                           |
| `max_cwnd`           | 64 MiB      | Pencere üst sınırı                           |
| `pacing_gain_ppm`    | 1 000 000   | Pacing kazancı, milyonda bir birim cinsinden |
| `burst_byte_max`     | 64 KiB      | Tek ani gönderim üst sınırı                  |
| `target_queue_delay` | 10 ms       | `Smooth` için hedef kuyruk gecikmesi         |

`Fixed` modunda `pacing_gain_ppm`, kazancı değil, bayt/saniye cinsinden sabit pacing hızını belirtir. `sanitized()` pencereyi ve hedef gecikmeyi makul aralıklara sınırlar.

### Kodlama, kod çözme ve sayısal araçlar

`CongestionConfig`, `CongestionMode`, `CongestionState` ve `CongestionSnapshot`, [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) içindeki `Encode` ve `Decode` trait'lerini uygular. `Duration`, mikrosaniye cinsinden `u64` olarak kodlanır; mod ve durum `u8` olarak kodlanır. Tanımsız enum değerleri hata döndürür. `SendDecision` ve `HighspeedTuning` yalnızca yerel olarak kullanılır, hat biçimine dahil edilmez.

`num` modülü, yazılım tabanlı 128 bit bölmeden kaçınmak için 64 bit sabit noktalı aritmetik kullanan `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec` sağlar; `time` modülü `micro` sağlar; `MinMax`, O(1) kayan pencere uç değer filtresidir. Teslimat bant genişliğini kendiniz tahmin etmeniz gerektiğinde, doğrudan `DeliveryRateEstimator` ve `RateSample`, `PktRateState` kullanabilirsiniz.

## Performans değerlendirmesi ayrıntıları

${ ./bench/detail.md }
