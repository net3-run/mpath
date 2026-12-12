# Ko'p yo'nalishli qonotish boshqaruvi

Har bir mantiqiy yo'nalish uchun I/O'siz, ajratishsiz, trait ob'ektsiz qonotish boshqaruvi taqdim etiladi: kiritiladigan ma'lumotlar — tasdiqlash, paket yo'qotilishi va muddat o'tishi namunalari; chiqariladigan ma'lumotlar — oynachak, pacing va yuborish qarori. Vaqtni chaqiruvchi tomone `Instant` sifatida uzatadi, boshqaruvchi taymer qo'zg'atmaydi.

Bir xil ulanishdagi ko'p yo'nalishlar mustaqil misllarga ega. To'rt xil algoritmlar `match` orqali statik yo'naltiriladi, ishlash davomida joyida almashdirilish mumkin bo'lib, oynachak, RTT, yo'ldagi baytlar va pacing holati meros qilinadi.

## Samaradorlik taqqoslashi

${ ./bench/overview.md }

## Ishlatish va interfeys

```rust
//! Tasdiqlash va paket yo'qotilishi namunalarini yuborish, yuborish qaroridan foydalanish va qonotish boshqaruvi rejimini joyida almashdirishni ko'rsatadi.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Ulanish qatlami bir yo'nalish tasdiqlash namunasini yuboradi
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Jadvallovchi hozir yuborish mumkinligini va yagona to'sat yuqori chegarasini so'raydi
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Ishlash davomida rejim joyida almashtiriladi, oynachak, RTT, yo'ldagi baytlar va pacing holati saqlanadi
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Paket yo'qotilish hodisasi Balanced oynachakni pasaytiradi
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Qayta almashtirganda qisqargan oynachak meros qilinadi, yana sekin qozirish boshlanmaydi
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Yaratish va almashtirish

`Congestion::new(mode, cfg, now)` belgilangan rejimdagi boshqaruvchini yaratadi, `with_default(cfg, now)` `Highspeed` rejimidan foydalanadi, `new_with_tuning` yuqori tezlikli dvigatel parametrlarini qo'shimcha ko'rsatadi, `from_core` mavjud `CoreState` dan tiklaydi.

`switch_mode(mode, now)` algoritmini joyida almashtiradi va eski rejim, yangi rejim hamda meros qilingan `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` ni o'z ichiga olgan `SwitchEvent` ni qaytaradi.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` ichki holatni so'rov yoki ko'chirish uchun ishlatiladi.

### Hodisa kiritishlari

`AckSample` maydonlari `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` va `delivered_time` dan iborat; `ack_delay` navbarda kechikishdan ayiriladi. `on_ack` yagona tasdiqlashni yuboradi, `on_ack_with` / `on_ack_rate` qo'shimcha tezlik namunasini biriktirishi mumkin.

`LossSample` ning `persistent` maydoni tiklash davri hali tuzatilmaganligini ko'rsatadi. `on_loss` paket yo'qotilishini yuboradi, `on_loss_detail(sample, repeat_loss)` qayta yuborilgan paketning yana yo'qotilganini (`repeat_loss`) belgilaydi (LADR); tiklash tanaffusi davridagi takrorlanuvchi yo'qotishlar oynachakni qayta qisqartirmaydi.

`on_timeout(now)` yo'ldagi baytlarni tozalaydi, oynachakni pastki chegaraga tushiradi va qayta so'rov boshlaydi. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` ECN qonotish belgilarini ishlaydi, `refund_spurious_loss(byte)` xato aniqlangan yo'qotilishlarni qaytaradi.

### Yuborish ro'yxati va so'rovlar

`on_sent(byte)` tarmoq adaptoriga uzatilgan baytlar sonini ro'yxatga oladi; `on_sent_at(byte, now)` yuborish vaqtini ham yozib qo'yadi, pacing hisobi uchun; `on_overhead_at` sarlavha xarajatlari bilan yuborilgan hajmni ro'yxatga oladi.

`decision(now)` `SendDecision` ni qaytaradi:

- `can_send`: yo'ldagi baytlar oynachakdan kichik bo'lishi.
- `pacing_delay`: keyingi pacing vaqt oynachasi ochilishigacha qancha vaqt kutish kerak.
- `cwnd`, `inflight`: joriy oynachak va yo'ldagi baytlar.
- `burst_byte_max`: yagona to'sat yuqori chegarasi, `min(sozlamalar chegarasi, cwnd)` qabul qilinadi; `Smooth` hali 8 KiB gacha toraytiradi. Chaqiruvchi tomone yo'nalish MTU va yuborish navbati qolgan qismiga nisbatan minimal qiymatni olishi hali kerak.

`pto()` qayta yuborish muddati o'tishini baholaydi, namunalar bo'lmaganda bir soniya; `pacing_wait_for(byte, now)` ko'rsatilgan baytlar sonini yuborish uchun kutish vaqtini qaytaradi.

`snapshot()` `CongestionSnapshot` ni qaytaradi, unda `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` va `state` mavjud. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` tez kirish taqdim etadi.

### Rejimlar

| Rejim       | Yondashuv                                                                                                            | Qo'llanish                                |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Kenglik va minimal RTT ni baholash, ProbeBw aylanmasi bo'yicha yo'naltirish va ProbeRtt oynachak pasaytirish so'rovi | Katta fayllar, zaxira                     |
| `Smooth`    | Navbarda kechikishni maqsad qiymatga yaqinlashtirish, doimiy bazaviy RTT ni yangilash                                | Orqa fon yangilanishlari, video, o'yinlar |
| `Balanced`  | Sekin qozirish, kubik o'sish, RFC 9438 paket yo'qotilishi pasaytish (beta = 0.7) va tiklash tanaffusi                | Standart umumiy                           |
| `Fixed`     | O'zgarmas oynachak va o'zgarmas pacing tezligi                                                                       | Cheklangan kanal, aniq testlar            |

`Highspeed` yetkazib berilgan kenglik, navbarda kechikish gradienti va yo'qotilish qiyshayishi asosida pacingni sozlaydi. Navbarda kechikish 10 ms dan past va o'smayotganda tasodifiy yo'qotish deb qaraladi: oynachak o'zgarmas, pacing `kenglik / (1 - yo'qotilish darajasi)` ga to'lanadi, yuqori chegara +25%, haqiqiy yo'qotishlar selektiv qayta yuborish bilan to'lanadi. ISP token bucket qisishini aniqlaganda o'lchangan tezlik qulflanadi, tezlik chegarasi yechilganda `2x → 4x → 8x` bosqichma-bosqich so'rovlar boshlanadi.

`Smooth` da navbarda kechikish `rtt - min_rtt - ack_delay` ga teng, me'yordan oshmagani va yo'qotilish yomonlashmagani holda yarim qilish o'tkazib yuboriladi; bazaviy RTT 60 soniya oynachasidan keyin yangilanadi. Yagona to'sat yuqori chegarasi o'zgarmas 8 KiB.

`Fixed` tasdiqlash va paket yo'qotilishining oynachakka ta'sirini e'tiborsiz qoldiradi, faqat statistikani yangilaydi; yangi misl sozlamalardagi o'zgarmas tezlikdan foydalanadi, ishlash davomida rejimga o'tganda joriy pacing tezligi saqlanib qoladi.

### Sozlamalar

| Maydon               | Standart qiymat | Ma'nosi                                 |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bayt     | Boshlang'ich oynachak                   |
| `min_cwnd`           | 2 400 bayt      | Oynachak pastki chegarasi               |
| `max_cwnd`           | 64 MiB          | Oynachak yuqori chegarasi               |
| `pacing_gain_ppm`    | 1 000 000       | Pacing o'sish, milliondan bir birlikda  |
| `burst_byte_max`     | 64 KiB          | Yagona to'sat yuqori chegarasi          |
| `target_queue_delay` | 10 ms           | `Smooth` ning maqsad navbada kechikishi |

`Fixed` rejimida `pacing_gain_ppm` o'zgarmas pacing tezligini ko'rsatadi, birlik sekundiga bayt, o'sish emas. `sanitized()` oynachak va maqsad kechikishini maqul diapazonga moslashtiradi.

### Kodlash/dekodlash va sonli vositalar

`CongestionConfig`, `CongestionMode`, `CongestionState` va `CongestionSnapshot` [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) ning `Encode` va `Decode` ni ishlaydi. `Duration` mikroskundda `u64` sifatida kodlanadi, rejim va holat `u8` sifatida kodlanadi; aniqlanmagan enum qiymatlari xatoni qaytaradi. `SendDecision` va `HighspeedTuning` faqat lokal ishlatiladi, chiziqli formatga kirmaydi.

`num` moduli `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec` funksiyalarini taqdim etadi; u 64 bitli fiksatsiyalangan nuqtali arifmetikadan foydalanib, dasturiy 128 bitli boʻlinishdan qochadi; `time` moduli `micro`ni taqdim etadi; `MinMax` O(1) siljuvchi oynali ekstremal filtrdir. Yetkazib berish oʻtkazish qobiliyatini mustaqil baholash zarur boʻlganda, bevosita `DeliveryRateEstimator` hamda `RateSample`, `PktRateState`dan foydalanish mumkin.

## Samaradorlik baholash tafsilotlari

${ ./bench/detail.md }
