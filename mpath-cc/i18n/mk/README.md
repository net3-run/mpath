# Многупатна контрола на конгестија

За секоја логичка патка обезбедува контрола на конгестиија без I/O, без алоцирање и без trait-објекти: внесува примероци за потврди, губење и истекување на рок, а изнесува прозорец, pacing и одлуки за испраќање. Времето се надоведува од повикувачот како `Instant`; контролерот не почнува таймери.

Повеќе патки на истата врска секоја држи независна инстанца. Четири алгоритами се статички диспачираат преку `match`; во тек на работа може да се префрли наместо и да се наследат прозорец, RTT, in-flight бајтови и pacing состојба.

## Споредба на перформансите

${ ./bench/overview.md }

## Користење и интерфејс

```rust
//! Демонстрира поставување примероци за потврди и губење, конзумирање одлуки за испраќање и префрлување на начин на контрола на конгестиија наместо.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Транспортниот слој пријавува еден примерок за потврда на патка
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Распоредувачот прашува дали сега може да испраќа и колкав е горниот лимит за еден burst
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Префрлување на начин наместо во тек на работа, чувајќи прозорец, RTT, in-flight бајтови и pacing состојба
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Настан за губење предизвикува повлечување на Balanced прозореќ
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // При следното префрлување се наследува намалениот прозорец, наместо повторно бавно стартнување
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Конструирање и префрлување

`Congestion::new(mode, cfg, now)` создава контролер со наведена начин, `with_default(cfg, now)` користи `Highspeed`, `new_with_tuning` дополнително наведува параметри за брзата состојка, `from_core` рестаурира од постојаво `CoreState`.

`switch_mode(mode, now)` менува алгоритам наместо и врата `SwitchEvent`, кој вклучува стара начин, нова начин и наследени `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` се користат за прашување или миграција на внатрешната состојба.

### Влез на настани

Полетоите на `AckSample` вклучуваат `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` и `delivered_time`; `ack_delay` се одзема од закаменето време. `on_ack` поставува еден примерок за потврда, `on_ack_with` / `on_ack_rate` можат да вклучат дополнителни примероци за брзина.

`persistent` во `LossSample` значи дека една рунда на оптување сè уште не е поправена. `on_loss` поставува губење, `on_loss_detail(sample, repeat_loss)` со `repeat_loss` означува повторно губење на resend пакет (LADR); повторени губења во периодот на оптување-ладење не го намалуваат прозореќ повторно.

`on_timeout(now)` ги чисти in-flight бајтовите, го спушта прозореќ до долната граница и повторно истражува. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` обработуваат ECN конгестиски ознаки, `refund_spurious_loss(byte)` враќа лажно-отбележано губење.

### Регистрирање и прашување за испраќање

`on_sent(byte)` регистрира бајти предадени на мрежната картичка; `on_sent_at(byte, now)` исто така го забележува моментот на испраќање за pacing пресметка; `on_overhead_at` регистрира волумен на испраќање вклучувајќи header-трошок.

`decision(now)` врата `SendDecision`:

- `can_send`: дали in-flight бајтовите се помалку од прозореќ.
- `pacing_delay`: колку време чекање до отворање на следниот pacing временски прозорец.
- `cwnd`, `inflight`: тековен прозорец и in-flight бајтови.
- `burst_byte_max`: горен лимит за еден burst, зема `min(конфигурисан лимит, cwnd)`; `Smooth` дополнително го стеснува на 8 KiB. Повикувачот сè уште мора да земе минимум со патка MTU и преостанок на испраќачката редица.

`pto()` врата проценка за рок на resend, една секунда кога нема примероци; `pacing_wait_for(byte, now)` врата време на чекање за испраќање на наведен бајти.

`snapshot()` врата `CongestionSnapshot`, кој содржи `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` и `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` овозможуваат брз пристап.

### Начини

| Начин       | Пристап                                                                                                | Примена                                   |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Пресметува пропусност и минимален RTT, ротација по ProbeBw и ProbeRtt спуштање-истражување на прозорец | Големи фајлови, backup                    |
| `Smooth`    | Закаменето време се приближува кон целна вредност, периодично освежување на базален RTT                | Позадински ажурирања, видео, игри         |
| `Balanced`  | Бавен старт, кубно зголемување, RFC 9438 повлечување на губење (beta = 0.7) и оптување-ладење          | По default општо                          |
| `Fixed`     | Фиксиран прозорец и фиксна pacing брзина                                                               | Ограничени врски, детерминистички тестови |

`Highspeed` комбинира испорачана пропусност, градиент на закаменето време и наклон на губење за да прилагоди pacing. Кога закаменето време е под 10 ms и не расте, се третира како насумично губење: прозореќ останува, pacing се компензира на `пропусност / (1 - стапка_на_губење)`, горна граница +25%, вистинското губење се дополнува со селективен resend. По препознавање ISP token-bucket одсец, се заклучува мерењена брзина; кога ограничувањето се отстрани, се истражува по `2x → 4x → 8x` степени.

Закаменето време кај `Smooth` е `rtt - min_rtt - ack_delay`; кога не е надминато и губењето не се влошило, се скочува намалувањето на половина; базалниот RTT се освежува по 60-секунден прозорец. Горниот лимит за еден burst е фиксиран на 8 KiB.

`Fixed` ги игнорира ефектите на потврди и губење врз прозореќ, само ги ажурира статистиките; нова инстанца користи фиксна брзина од конфигурацијата, префрлување во тек на работа ја користи тековната pacing брзина.

### Конфигурација

| Поле                 | Default вредност | Значење                              |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 бајти     | Почетен прозорец                     |
| `min_cwnd`           | 2 400 бајти      | Долен лимит на прозорец              |
| `max_cwnd`           | 64 MiB           | Горен лимит на прозорец              |
| `pacing_gain_ppm`    | 1 000 000        | Pacing добивка, во милиони-ти делови |
| `burst_byte_max`     | 64 KiB           | Горен лимит за еден burst            |
| `target_queue_delay` | 10 ms            | Целно закаменето време за `Smooth`   |

Во `Fixed` начин, `pacing_gain_ppm` значи фиксна pacing брзина, во бајти во секунда, наместо добивка. `sanitized()` ги става прозореќ и целното закаменето време во рамништа.

### Кодирање/декодирање и нумерички алатки

`CongestionConfig`, `CongestionMode`, `CongestionState` и `CongestionSnapshot` ја имплементираат [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) `Encode` и `Decode`. `Duration` се кодира како микросекунди `u64`, начин и состојба се кодираат како `u8`; недефинирани enum вредности вратуваат грешка. `SendDecision` и `HighspeedTuning` се користат само локално, не влегуваат во wire format.

Модулот `num` ги обезбедува `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, користејќи 64-битна фиксна аритметика за да се избегне софтверско 128-битно делење; модулот `time` го обезбедува `micro`; `MinMax` е O(1) филтер за екстремни вредности со лизгачки прозорец. Кога треба самостојно да го процените пропусниот опсег на испорака, можете директно да ги користите `DeliveryRateEstimator` и `RateSample`, `PktRateState`.

## Детали на перформансните оценки

${ ./bench/detail.md }
