# Вишепутна контрола конгестије

Пружа контролу конгестије за сваку логичку путању — без I/O, без алокације и без trait објеката: улазе примерци потврде, губитка пакета и истекла времена, излазе прозор, pacing и одлука о слању. Времене прослеђује позивалац преко `Instant`, контролер не покреће тајмере.

Више путања у истој вези чувају независне инстанце. Четири алгоритма се статички диспашују преко `match`, а током рада се могу заменити in-place уз наслеђивање прозора, RTT, бајтова у лету и pacing стања.

## Упооређење перформанси

${ ./bench/overview.md }

## Корисење и интерфејс

```rust
//! Пример: слање примерака потврде и губитка, трошење одлука о слању и in-place промена режима контроле конгестије.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Транспортни слој пријављује један примерак потврде путање
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Планирач упитује да ли је тренутно могуће слање и максималну границу једног burst-а
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // In-place промена режима током рада, с очувањем прозора, RTT, бајтова у лету и pacing стања
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Догађај губитка пакета узрокује повлачење прозора у режиму Balanced
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Приновој промени наслеђује се сужени прозор, а не поновни slow start
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Конструисање и промена

`Congestion::new(mode, cfg, now)` креира контролер за дати режим, `with_default(cfg, now)` користи `Highspeed`, `new_with_tuning` додатно спецификује параметре брзог engine-а, `from_core` риставља из постојећег `CoreState`.

`switch_mode(mode, now)` замењује алгоритам in-place и враћа `SwitchEvent` који садржи стари режим, нови режим и наслеђене `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` служе за упит или миграцију интерног стања.

### Улаз догађаја

Поља `AckSample` обухватају `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` и `delivered_time`; `ack_delay` се одузима од кашњења у реду. `on_ack` слање једне потврде, `on_ack_with` / `on_ack_rate` могу да приложе додатне примерке брзине.

Поље `persistent` у `LossSample` означава да један recovery круг још није речен. `on_loss` пријављује губитак пакета, `on_loss_detail(sample, repeat_loss)` користи `repeat_loss` да означе поновни губитак ретрансмитованог пакета (LADR); поновљени губици током recovery cooldown периода не смањују прозор поново.

`on_timeout(now)` чисти бајтове у лету, спушта прозор на доњу границу и поново покреће откривање. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` обрађује ECN ознаке конгестије, `refund_spurious_loss(byte)` враћа лажно детектоване губитке.

### Регистровање слања и упити

`on_sent(byte)` региструје број бајтова предатих мрежном контролеру; `on_sent_at(byte, now)` додатно бележи време слања за pacing прорачунавање; `on_overhead_at` региструје количину слања укључујући header претовар.

`decision(now)` враћа `SendDecision`:

- `can_send`: да ли су бајтови у лету мањи од прозора.
- `pacing_delay`: колико дugo се чека до отварања следећег pacing временског прозора.
- `cwnd`, `inflight`: текући прозор и бајтови у лету.
- `burst_byte_max`: горња граница по једном burst-у, узима се `min(конфигурационо ограничење, cwnd)`; `Smooth` додатно сужава на 8 KiB. Позивалац и даље мора да узме минимум са MTU путање и слободним простором у send реду.

`pto()` враћа процену retransmit timeout-а, по подразумевано једна секунда када нема примерака; `pacing_wait_for(byte, now)` враћа време чекања за слање датог броја бајтова.

`snapshot()` враћа `CongestionSnapshot` који садржи `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` и `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` нуде скраћени приступ.

### Режимови

| Режим       | Приступ                                                                                      | Намена                                      |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Процењује пропусни опсег и минимални RTT, ротира по ProbeBw и ради ProbeRtt сузивање прозора | Велики фајлови, бекап                       |
| `Smooth`    | Кашњење у реду се приближава циљној вредности, периодично освежавање базног RTT              | Позадинска ажурирања, видео, игре           |
| `Balanced`  | Slow start, кубни раст, повлачење по RFC 9438 губицима (beta = 0.7) и recovery cooldown      | Подразумевани, општи                        |
| `Fixed`     | Фиксни прозор и фиксна pacing брзина                                                         | Ограничени линкови, детерминистички тестови |

`Highspeed` прилагођава pacing комбинованим проценом достављеног пропусног опсега, градијентом кашњења у реду и нагибом губитка. Када је кашњење у реду испод 10 ms и не расте, третира се као случајан губитак: прозор остаје неизмењен, pacing се компензира на `пропусни опсег / (1 - стопа губитка)`, са горњом границом +25%, стварни губици се попуњавају селективном ретрансмисијом. По препознавању ISP token bucket сечења, фiksира се мерење брзина, а када се ограничење подигне, истражује се по степеницима `2x → 4x → 8x`.

Кашњење у реду за `Smooth` је `rtt - min_rtt - ack_delay`, када није превалено и губитак се није погоршао, скочи се на полаовање; базни RTT се освежава након 60-секундног прозора. Горња граница једног burst-а је фиксна на 8 KiB.

`Fixed` занемарује утицај потврда и губитака на прозор, освежава само статистику; нова инстанца користи фиксну брзину из конфигурације, док при улазу током рада преноси тренутну pacing брзину.

### Конфигурација

| Поље                 | Подразумевана вредност | Значење                                   |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 бајтова         | Иницијални прозор                         |
| `min_cwnd`           | 2 400 бајтова          | Доња граница прозора                      |
| `max_cwnd`           | 64 MiB                 | Горња граница прозора                     |
| `pacing_gain_ppm`    | 1 000 000              | Пacing добит, у јединицама од милионитине |
| `burst_byte_max`     | 64 KiB                 | Горња граница једног burst-а              |
| `target_queue_delay` | 10 ms                  | Циљно кашњење у реду за `Smooth`          |

У режиму `Fixed`, `pacing_gain_ppm` означава фиксну pacing брзину, у јединицама бајтова по секунди, а не добит. `sanitized()` клипа прозор и циљно кашњење у разуман опсег.

### Кодинг/декодинг и нумерички алати

`CongestionConfig`, `CongestionMode`, `CongestionState` и `CongestionSnapshot` реализују `Encode` и `Decode` из [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` се кодира као микросекунде `u64`, режим и стање се кодују као `u8`; недефинисане енутске вредности враћају грешку. `SendDecision` и `HighspeedTuning` се користе само локално и не улазе у линијски формат.

`num` модул пружа `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, користи 64-битне операције са фиксном тачком да избегне софтверско 128-битно дељење; `time` модул пружа `micro`; `MinMax` је O(1) филтер екстремних вредности клизног прозора. Када је потребно самостално проценити пропусни опсег испоруке, можете директно користити `DeliveryRateEstimator` и `RateSample`, `PktRateState`.

## Деталји перформансних евалуација

${ ./bench/detail.md }
