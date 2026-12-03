# Plurvoja congesta kontrolo

Por ĉiu logika vojo, provadi congesta kontrolo sen I/O, sen aloko, sen trait-objekto: enigo de konfirmaj, paketa-perdaj kaj tempolimitaj provoj; eligo de fenestro, taktado kaj sendodecido. La tempo estas transdonata de la vokanto per `Instant`; la kontrolilo ne lanĉas tempomilojn.

Multaj vojoj de la sama konekto havas sendependajn instancojn. La kvar algoritmoj uzas `match` por statika sendisdo; dum la funkcio eblas loka ŝaltado kaj heredi fenestron, RTT, vojaĝantajn bajtojn kaj taktadan staton.

## Performanca komparo

${ ./bench/overview.md }

## Uzo kaj interfaco

```rust
//! Demonstras submeton de konfirmaj kaj perditaj provoj, konsumon de sendodecidoj kaj lokan ŝaltadon de congesta kontrola reĝimo.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // La transdona nivelo raportas unu vojan konfirman provon
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // La planilo demandas ĉu sendebla nun kaj la ekzela limo por unu saldo
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Dum la funkcio ŝaltu reĝimon loka, konservante fenestron, RTT, vojaĝantajn bajtojn kaj taktadan staton
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Paketa perdo faras la Balanced-fenestron cedi
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Ĉe denova ŝaltado heredu la reduktitan fenestron, ne malrapidan rekomencon
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Konstruo kaj ŝaltado

`Congestion::new(mode, cfg, now)` kreas kontrolilon de la indikita reĝimo; `with_default(cfg, now)` uzas `Highspeed`; `new_with_tuning` aldonas parametrojn por la rapida motoro; `from_core` restoras el ekzistanta `CoreState`.

`switch_mode(mode, now)` anstataŭas la algoritmon loka kaj returnas `SwitchEvent`, kiu enhavas la malnovan reĝimon, la novan reĝimon kaj la hereditajn `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` servas por demandi aŭ migrigi internan staton.

### Eventa enigo

La laŭdoj de `AckSample` enhavas `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` kaj `delivered_time`; `ack_delay` elpreniĝas el la vica tempoperdo. `on_ack` submetas unu konfirmon; `on_ack_with` / `on_ack_rate` povas aldoni ekstraŭ rapidoprovojn.

En `LossSample`, `persistent` indikas ke restaŭra rondo ankoraŭ ne riparatas. `on_loss` submetas perdon; `on_loss_detail(sample, repeat_loss)` markas per `repeat_loss` ke resendita paketo denove perdiĝis (LADR); ripetataj perdoj ene de rekuperacia paŭzo ne reduktas la fenestron duoble.

`on_timeout(now)` malplenigas la vojaĝantajn bajtojn, malaltas la fenestron al la malsupra limo kaj denove provas. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` traktas ECN-ecan konĝsignalon; `refund_spurious_loss(byte)` restas misidentigitan perdon.

### Sendo-registrado kaj demando

`on_sent(byte)` registras la bajtojn donitajn al la retna kartelo; `on_sent_at(byte, now)` samtempe notas la sendomomenton por taktada kalkuligo; `on_overhead_at` registras sendokvanton inkluzive de kaptajn ŝargojn.

`decision(now)` returnas `SendDecision`:

- `can_send`: ĉu la vojaĝantaj bajtoj estas malplena ol la fenestro.
- `pacing_delay`: kiom da tempo restas ĝis la malfermo de la sekvanta taktada fenestro.
- `cwnd`, `inflight`: la nuna fenestro kaj la vojaĝantaj bajtoj.
- `burst_byte_max`: la ekzela limo por unu saldo, premita kiel `min(agorda limo, cwnd)`; `Smooth` plifirmas ĝin al 8 KiB. La vokanto devas ankaŭ preni la minimumon kun la voja MTU kaj la senda vicmalkonsumo.

`pto()` returnas la resendan tempolimproksimumon; sen provoj ĝi estas unu sekundo. `pacing_wait_for(byte, now)` returnas la atendotempon por sendi la indikitajn bajtojn.

`snapshot()` returnas `CongestionSnapshot`, enhavante `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` kaj `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` havas rapidan aliron.

### Reĝimoj

| Reĝimo      | Ideo                                                                                            | Uzo                                  |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Taksas larĝebonon kaj minimuman RTT; rondas laŭ ProbeBw kaj faras ProbeRtt fenestran malaltigon | Grandaj dosieroj, kopioj             |
| `Smooth`    | Proksimigas vic-vortan tempoperdon al celo; periodale ĝisdatigas la bazan RTT                   | Fona ĝisdatigo, video, ludoj         |
| `Balanced`  | Malrapida komenco, kuba kresko, RFC 9438 perdata cedejo (beta = 0.7) kaj rekuperacia paŭzo      | Defaŭta ĝenerala                     |
| `Fixed`     | Fiksa fenestro kaj fiksa taktada rapido                                                         | Limigitaj ligiloj, determinaj testoj |

`Highspeed` adaptas taktadon laŭ la larĝebono, vica tempoperda gradiento kaj perda deklivo. Se la vica tempoperdo estas sub 10 ms kaj ne kreskas, la perdoj traktatas kiel hazardaj: la fenestro restas, la taktado kompensas al `larĝebono / (1 - perdata proporcio)`, kun supra limo +25%; realaj perdoj plenigiĝas per selekta resendado. Post rekono de ISP tokenujo-tranĉo, la mezurita rapido verŝlosiĝas; ĉe limigodejigo la esplorado sekvas `2x → 4x → 8x` ŝtupojn.

La vica tempoperdo de `Smooth` estas `rtt - min_rtt - ack_delay`; ĝis la limo ne trapasas kaj la perdoj ne plimalboniĝas, la duonigo proksimitas; la baza RTT ĝisdatiĝas post 60-sekunda fenestro. La ekzela limo por unu saldo fiksas je 8 KiB.

`Fixed` ignoras la efikojn de konfirmoj kaj perdoj sur la fenestro, nur ĝisdatigas statistikon; nova instanco uzas la fiksan rapidon el la agordo; dum funkcio, ŝaltado sekvas la nunan taktadan rapidon.

### Agordo

| Laŭdo                | Defaŭta valoro | Signifo                              |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bajtoj  | Komencia fenestro                    |
| `min_cwnd`           | 2 400 bajtoj   | Malsupra fenestra limo               |
| `max_cwnd`           | 64 MiB         | Supra fenestra limo                  |
| `pacing_gain_ppm`    | 1 000 000      | Taktada gajno, milionumo kiel unuo   |
| `burst_byte_max`     | 64 KiB         | Ekzela limo por unu saldo            |
| `target_queue_delay` | 10 ms          | Celo de vica tempoperdo por `Smooth` |

En `Fixed` reĝimo, `pacing_gain_ppm` indikas fiksani taktadan rapidon, en bajtoj per sekundo, ne gajnon. `sanitized()` limigas fenestron kaj celan vortan tempoperdon al raciaj intervaloj.

### Kodado/dekodado kaj nombraj iloj

`CongestionConfig`, `CongestionMode`, `CongestionState` kaj `CongestionSnapshot` implementas `Encode` kaj `Decode` de [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` kodiĝas kiel mikrosekundo `u64`; reĝimoj kaj statoj kodiĝas kiel `u8`; nedifinitaj enum-valoj returnas eraron. `SendDecision` kaj `HighspeedTuning` uzatas nur loke kaj ne eniras la linian formaton.

La modulo `num` provas `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, per 64-bitaj fiks-punktaj operacioj por eviti software-an 128-bitan dividadon; la modulo `time` provas `micro`; `MinMax` estas O(1) glitvinduĥa ekstremvalua filtrilo. Kiam necesas mem taksi la liveran larĝbendon, oni povas rekte uzi `DeliveryRateEstimator` kaj `RateSample`, `PktRateState`.

## Detaloj de performansaj pruvoj

${ ./bench/detail.md }
