# Daļceļa pūlīta kontrolēšana

Katram loģiskajam ceļam sniedz pūlīta kontrolēšanu bez I/O, bez atmiņas piešķiršanas un bez trait objektiem: ievadā apstiprinājumu, pakšu zudušo un laika beigu sasniegšanas paraugi, izvadā loga, pacing un sūtīšanas lēmumi. Laiku saucējs nodod kā `Instant`, kontroleris nesāks laika sākumu.

Katrs ceļš vienā savienojumā satur neatkarīgu instanci. Četri algoritmi izmanto `match` statiskai izvēlei; izpildē var pārslēgties vietā, mantot loga, RTT, ceļā esošos baītes un pacing stāvokli.

## Veiktspējas salīdzinājums

${ ./bench/overview.md }

## Lietošana un saskarne

```rust
//! Demonstrē apstiprinājumu un pakšu zudušo paraugu iesniegšanu, sūtīšanas lēmumu apstrādi un pūlīta kontrolēšanas režima vietā pārslēgšanu.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Transporta slānis ziņo par viena ceļa apstiprinājuma paraugu
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Planotājs vaicā, vai pašlaik ir atļauts sūtīt, un viena burst robeža
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Izpildē vietā pārslēdz režimu, saglabājot loga, RTT, ceļā esošos baītes un pacing stāvokli
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Pakšu zuduma notikums liek Balanced logam atkāpties
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Pārslēdzot vēlreiz, tiek mantota samazinātā loga, nevis sākas jauna lēnums starta
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Konstruēšana un pārslēgšana

`Congestion::new(mode, cfg, now)` izveido kontroleri norādītajā režīmā, `with_default(cfg, now)` izmanto `Highspeed`, `new_with_tuning` papildus norāda augstā ātruma dzinēja parametrus, `from_core` atjauno no esošā `CoreState`.

`switch_mode(mode, now)` vietā nomaina algoritmu un atgriež `SwitchEvent`, kurā iekļauts vecais režīms, jaunais režīms un mantotā `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` izmanto iekšējā stāvokļa vaicāšanai vai pārnešanai.

### Notikumu ievade

`AckSample` lauki ietver `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` un `delivered_time`; `ack_delay` tiek atņemts no rindas gaidīšanas laika. `on_ack` iesniedz viena apstiprinājuma paraugu, `on_ack_with` / `on_ack_rate` var pievienot papildu ātruma paraugus.

`LossSample` lauks `persistent` norāda, ka atjaunošanas kārta vēl nav novērsta. `on_loss` iesniedz pakšu zudumu, `on_loss_detail(sample, repeat_loss)` ar `repeat_loss` atzīmē pārsūtīta pakas atkārtotu zudumu (LADR); atkārtots zudums atjaunošanas atvēsšanās periodā nesamazina logu atkārtoti.

`on_timeout(now)` iztīra ceļā esošos baītes, loga tiek samazināta līdz apakšējai robežai un sākas atkārtota pētniecība. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` apstrādā ECN pūlīta marķējumus, `refund_spurious_loss(byte)` atgriež kļūdaini noteiktos pakšu zudumus.

### Sūtīšanas reģistrācija un vaicājumi

`on_sent(byte)` reģistrē baīšu skaitu, kas nodots tīkla kartei; `on_sent_at(byte, now)` vienlaikus reģistrē sūtīšanas laiku, kas nepieciešams pacing aprēķinam; `on_overhead_at` reģistrē sūtīšanas apjomu kopā ar galviņu pārziemojumu.

`decision(now)` atgriež `SendDecision`:

- `can_send`: vai ceļā esošie baītes ir mazāki par logu.
- `pacing_delay`: cik ilgi jāgaida līdz nākamajam pacing laika loga atvēršanai.
- `cwnd`, `inflight`: pašreizējā loga un ceļā esošie baītes.
- `burst_byte_max`: viena burst robeža, ņemot `min(konfigurācijas robeža, cwnd)`; `Smooth` papildus sašaurina līdz 8 KiB. Saucējam jāsalīdzina arī ar ceļa MTU un sūtīšanas rindas atlikumu.

`pto()` atgriež pārsūtīšanas laika beigu sasniegšanas novērtējumu; bez parauga tas ir viena sekunde; `pacing_wait_for(byte, now)` atgriež laiku, kas nepieciešams norādīta baīšu sūtīšanai.

`snapshot()` atgriež `CongestionSnapshot`, kas satur `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` un `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` piedāvā ātro piekļuvi.

### Režimi

| Režīms      | Pieeja                                                                                                       | Lietojums                                |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Joslas platuma un minimālā RTT novērtēšana, ProbeBw rotācija un ProbeRtt loga samazināšanas pētniecība       | Lielas datnes, dublēšana                 |
| `Smooth`    | Rindas gaidīšanas laika tuvošana mērķa vērtībai, periodiski atjauninot bāzes RTT                             | Fona atjauninājumi, video, spēles        |
| `Balanced`  | Lēnums starta, kubiskais pieaugums, RFC 9438 pakšu zuduma atkāpšanās (beta = 0.7) un atjaunošanas atvēsšanās | Noklusējuma vispārējais                  |
| `Fixed`     | Fiksēta loga un fiksēts pacing ātrums                                                                        | Ierobežoti kanali, deterministiski testi |

`Highspeed` saskaņo pacing ar piegādes joslas platumu, rindas gaidīšanas laika gradientu un pakšu zuduma slīpumu. Ja rindas gaidīšanas laiks ir zem 10 ms un nepietek, tas tiek apstrādāts kā nejaušs pakšu zudums: loga nemainās, pacing kompensē līdz `joslas platums / (1 - zuduma likme)`, robeža +25 %, īsti zudušās papildina ar selektīvo pārsūtīšanu. Atzīstot ISP token bucket sagriešanu, tiek fiksēts reāli izmērītais ātrums; ierobežojuma atvieglošanas gadījumā pētniecība notiek pa pakāpiņām `2x → 4x → 8x`.

`Smooth` rindas gaidīšanas laiks ir `rtt - min_rtt - ack_delay`; ja mērķis nav pārsniegts un pakšu zudumi nav pasliodinājušies, logas puse tiek pārieta; bāzes RTT tiek atjaunots pēc 60 sekunžu loga. Viens burst maksimālais apjoms ir fiksēts 8 KiB.

`Fixed` ignorē apstiprinājumu un pakšu zudumu ietekmi uz logu, atjauno tikai statistiku; jauni izveidota instancija izmanto konfigurācijā norādīto fiksēto ātrumu, bet pārslēdzoties izpildē tiek turpināts pašreizējais pacing ātrums.

### Konfigurācija

| Lauks                | Noklusējums   | Nozīme                                 |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 baītes | Sākotnējā loga                         |
| `min_cwnd`           | 2 400 baītes  | Logas apakšējā robeža                  |
| `max_cwnd`           | 64 MiB        | Logas augšējā robeža                   |
| `pacing_gain_ppm`    | 1 000 000     | Pacing ienesīgums, miljondajās daļās   |
| `burst_byte_max`     | 64 KiB        | Viena burst robeža                     |
| `target_queue_delay` | 10 ms         | `Smooth` mērķa rindas gaidīšanas laiks |

`Fixed` režīmā `pacing_gain_ppm` norāda fiksētu pacing ātrumu baītes sekundē, nevis ienesīgumu. `sanitized()` ierobežo loga un mērķa gaidīšanas laiku pie atbilstošām robežām.

### Kodēšana/atkodēšana un skaitliskie rīki

`CongestionConfig`, `CongestionMode`, `CongestionState` un `CongestionSnapshot` implementē [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) `Encode` un `Decode`. `Duration` tiek kodēts kā mikrosekunžu `u64`, režīmi un stāvokļi kā `u8`; nedefinētas uzskaitījuma vērtības atgriež kļūdu. `SendDecision` un `HighspeedTuning` izmanto tikai lokāli, netiek iekļauti līnijas formātā.

`num` modulis sniedz `mul_div`、`mul_div_ppm`、`mul_div_ns`、`byte_per_sec`, izmantojot 64 bitu fiksētā komata aritmētiku, lai izvairītos no 128 bitu programmatūras dalīšanas; `time` modulis sniedz `micro`; `MinMax` ir O(1) slīdošā loga ekstrēmu filtrs。Ja nepieciešams patstāvīgi novērtēt piegādes joslas platumu, var tieši izmantot `DeliveryRateEstimator` kopā ar `RateSample`、`PktRateState`。

## Veiktspējas izmērīšanas detalizācija

${ ./bench/detail.md }
