# Çoxyollu sıxışma nəzarəti

Hər bir logical yol üçün I/O'suz, xatirə ayrılması olmayan, trait obyektsiz sıxışma nəzarəti: təsdiqləmə, paket itkisi və timeout nümunələrini qəbul edir; pəncərə, pacing və göndərmə qərarını nəticə kimi verir. Vaxtı çağırıcı `Instant` kimi ötürür, nəzarətçi zamanlayıcı başlatmır.

Eyni bağlantının müxtəlif yolları hər biri müstəqil instansiya saxlayır. Dörd alqoritm `match` ilə statik yayılımla həyata keçirilir; icra zamanı yerindəcə dəyişdirilə bilir və pəncərə, RTT, yoldakı baytlar və pacing vəziyyətini irs götürür.

## Performans müqayisəsi

${ ./bench/overview.md }

## İstifadə və interfeys

```rust
//! Təsdiqləmə və paket itkisi nümunələrinin təqdimi, göndərmə qərarının istismarı və yerindəcə sıxışma nəzarəti rejiminin dəyişdirilməsi nümunəsi.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Ötürmə qatı bir yol təsdiqi nümunəsini bildirdi
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Planlayıcı hazırda göndərməyə icadın olub-olmadığını və tək partiya partlayan göndərmə limitini soruşur
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // İşləmə zamanı yerindəcə rejimi dəyişdirir; pəncərəni, RTT-i, yoldakı baytları və pacing vəziyyətini qoruyur
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Paket itkisi hadisəsi Balanced pəncərəsinin geri çəkilməsinə səbəb olur
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Yenidən dəyişmə zamanı kiçaldılmış pəncərəni irs götürür, növbəti yava start etməz
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Yaratma və dəyişmə

`Congestion::new(mode, cfg, now)` göstərilən rejimdə nəzarətçi yaradır, `with_default(cfg, now)` `Highspeed` istifadə edir, `new_with_tuning` əlavə sürətli mühərrikin parametrlərini təyin edir, `from_core` mövcud `CoreState`-dən bərpa edir.

`switch_mode(mode, now)` alqoritmi yerindəcə əvəz edir və `SwitchEvent` qaytarır; bu hadisə köhnə rejimi, yeni rejimi və irs götürülən `cwnd`-i, `ssthresh`-i, `srtt`-ni, `min_rtt`-ni, `inflight`-i, `pacing_rate`-i ehtiva edir.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` daxili vəziyyəti soruşmaq və ya köçürmək üçün istifadə olunur.

### Hadisə girişi

`AckSample`-in sahələri arasında `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` və `delivered_time` var; `ack_delay` növbə gecikməsindən çıxılır. `on_ack` tək təsdiqi təqdim edir, `on_ack_with` / `on_ack_rate` əlavə sürət nümunəsini əhatə edə bilər.

`LossSample`-in `persistent` sahəsi bir bərpa dövrünün hələ düzəlmədiyini göstərir. `on_loss` paket itkisini təqdim edir, `on_loss_detail(sample, repeat_loss)` `repeat_loss` ilə yenidən göndərilmiş paketin yenə itkinə (LADR) işarə qoyur; bərpa soyuma dövründə təkrarlanan paket itkiləri pəncərəni təkrar kiçaltmır.

`on_timeout(now)` yoldakı baytları təmizləyir, pəncərəni aşağı səviyyəyə endirir və yenidən axtarışa keçir. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` ECN sıxışma işarələrini işləyir, `refund_spurious_loss(byte)` səhv müəyyən edilmiş paket itkisini qaytarır.

### Göndərmə qeydiyyatı və sorğu

`on_sent(byte)` şəbəkə kartına ötürülən bayt sayını qeydə alır; `on_sent_at(byte, now)` göndərmə anını qeydə alaraq pacing hesablaması üçün istifadə olunur; `on_overhead_at` başlıq yüklü göndərmə həcmini qeydə alır.

`decision(now)` `SendDecision` qaytarır:

- `can_send`: yoldakı baytlar pəncərədən kiçikdir, yoxsa.
- `pacing_delay`: növbəti pacing zaman pəncərəsinin açılması neçə vaxt gözləməli.
- `cwnd`, `inflight`: cari pəncərə və yoldakı baytlar.
- `burst_byte_max`: tək partlayan göndərmə limiti, `min(konfiqurasiya limiti, cwnd)` götürülür; `Smooth` onu 8 KiB-ə daraltır. Çağırçı yolun MTU-si və göndərmə növbəsinin azad yeri ilə minimumu götürməlidir.

`pto()` yenidən göndərmə timeout-unun qiymətini qaytarır, nümunə olmasa bir saniyədir; `pacing_wait_for(byte, now)` göstərilən bayt sayını göndərmək üçün gözlənməli vaxtı qaytarır.

`snapshot()` `CongestionSnapshot` qaytarır; `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` və `state` daxildir. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` sürətli çıxış təmin edir.

### Rejimlər

| Rejim       | Əsas fikir                                                                                                           | Tətbiq sahəsi                         |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Band genişliyi və minimum RTT-in qiymətləndirilməsi, ProbeBw dövrü ilə fırlanma və ProbeRtt pəncərə azaltma axtarışı | Böyük fayllar, ehtiyat nüsxəsi        |
| `Smooth`    | Növbə gecikməsinin hədəf dəyərinə yaxınlaşdırılması, dövrəli əsas RTT yeniləməsi                                     | Fon yeniləməsi, video, oyun           |
| `Balanced`  | Yava start, kubik artım, RFC 9438 paket itkisi geri çəkilməsi (beta = 0.7) və bərpa soyutması                        | Standart ümumi                        |
| `Fixed`     | Sabit pəncərə və sabit pacing sürəti                                                                                 | Məhdud zəncirlər, müəyyənlik testləri |

`Highspeed` çatdırılan band genişliyini, növbə gecikməsi qradientini və paket itkisi əyrisini birləşdirərək pacing-i tənzimləyir. Növbə gecikməsi 10 ms-dən aşağı olub artmırsa, təsadüfi paket itkisi kimi müalicə olunur: pəncərə dəyişmir, pacing `band genişliyi / (1 - itki faizi)` kimi kompensasiya olunur, limit +25%, real itkiləri seçməli yenidən göndərmə ödəyir. ISP token bucket kəsməsi aşkar olunduqda ölçülən sürət qismə tutulur, sürət limiti aradan qaldırıldıqda `2x → 4x → 8x` pilləli axtarış aparılır.

`Smooth`-da növbə gecikməsi `rtt - min_rtt - ack_delay` kimi hesablanır; hədəfdən aşmayıb və paket itkisi pisləşməyibsə yarısı atlanır; əsas RTT 60 saniyəlik pəncərədən sonra yenilənir. Tək partlayan göndərmə limiti sabit 8 KiB-dir.

`Fixed` təsdiqləmə və paket itkisinin pəncərəyə təsirini nəzərə almır, yalnız statistikaları yeniləyir; yeni instansiya konfiqurasiyadakı sabit sürəti istifadə edir, işləmə zamanı keçid olduqda cari pacing sürəti qoruyur.

### Konfiqurasiya

| Sahə                 | Standart qiymət | Mənası                            |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bayt     | Başlanğıc pəncərə                 |
| `min_cwnd`           | 2 400 bayt      | Pəncərənin aşağı səviyyəsi        |
| `max_cwnd`           | 64 MiB          | Pəncərənin yuxarı səviyyəsi       |
| `pacing_gain_ppm`    | 1 000 000       | Pacing qazancı, milyonun birində  |
| `burst_byte_max`     | 64 KiB          | Tək partlayan göndərmə limiti     |
| `target_queue_delay` | 10 ms           | `Smooth`-un hədəf növbə gecikməsi |

`Fixed` rejimində `pacing_gain_ppm` sabit pacing sürətini göstərir, vahidi bayt/saniyədir, qazanç deyil. `sanitized()` pəncərə və hədəf gecikməni məntiqli diapazona sıxır.

### Kodlaşdırma-dekodlaşdırma və rəqəmi alətlər

`CongestionConfig`, `CongestionMode`, `CongestionState` və `CongestionSnapshot` [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)-in `Encode` və `Decode`-ni həyata keçirir. `Duration` mikrosaniyə `u64` kimi kodlaşdırılır, rejim və vəziyyət `u8` kimi kodlaşdırılır; təyin olunmamış enum dəyərləri səhv qaytarır. `SendDecision` və `HighspeedTuning` yalnız lokal istifadə üçün nəzərdə tutulub, xətt formatına daxil edilmir.

`num` modulu `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec` təqdim edir və 64 bitlik sabit nöqtə hesablamaları ilə proqram təminatında 128 bitlik bölmədən qaçır; `time` modulu `micro` təqdim edir; `MinMax` O(1) sürüşən pəncərə ekstremum filtrdir. Çatdırılma zolaq genişliyini özünüz təxmin etmək lazım olduqda, birbaşa `DeliveryRateEstimator` və `RateSample`, `PktRateState` istifadə edə bilərsiniz.

## Performans qiymətləndirməsi təfərrüatları

${ ./bench/detail.md }
