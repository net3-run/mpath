# Veelpad-congestiebeheer

Lewer congestiebeheer vir elke logiese pad sonder I/O, sonder geheue-toewysing en sonder trait-objekte: aanvaar bevestigings-, paksverlies- en tydsverstreke monster; lewer venster, pacing en uitsendbesluite. Tyd word deur die roepaar as 'n `Instant` oorgedra; die beheerder begin nie timers nie.

Meervoudige pade van dieselfde verbinding hou elk 'n onafhanklike instansie. Vier algoritmes word staties vertak met `match`, en kan tydens uitvoering op die plek omskakel terwyl venster, RTT, in-vlug-baietes en pacing-status geërf word.

## Prestasievergelyking

${ ./bench/overview.md }

## Gebruik en koppelvlak

```rust
//! Demos die oordrag van bevestigings- en paksverliesmonster, verbruik van uitsendbesluite en op-die-plak-omskakeling van congestiebeheermode.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Transportlaag meld 'n enkele padbevestigingmonster
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Skeduleerder navra of daar tans gestuur kan word en die eenmalige uitbarstingslimiet
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Skakel die modus op die plek om tydens uitvoering, behou venster, RTT, in-vlug-baietes en pacing-status
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Paksverliesgebeurtenis veroorsaak dat die Gebalanseerde venster terugwen
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // By herhaalde omskakeling erf die verkleinde venster, in plaas van 'n nuwe stadige opstart
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Konstruksie en omskakeling

`Congestion::new(mode, cfg, now)` skep 'n beheerder in die gespesifiseerde modus; `with_default(cfg, now)` gebruik `Highspeed`; `new_with_tuning` spesifiseer addisionele hoëspoed-motorparameters; `from_core` herstel van 'n bestaande `CoreState`.

`switch_mode(mode, now)` vervang die algoritme op die plek en keer 'n `SwitchEvent` terug wat die ou modus, nuwe modus en geërfde `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` bevat.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` word gebruik om interne status te bevraag of oordra.

### Gebeurtenis-invoer

Die velde van `AckSample` sluit in `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` en `delivered_time`; `ack_delay` word van die wagtou-vertraaging afgetrek. `on_ack` dien 'n enkele bevestiging; `on_ack_with` / `on_ack_rate` kan addisionele tempo monster saamdra.

Die `persistent`-veld van `LossSample` dui aan dat 'n herstelronde steeds nie herstel is nie. `on_loss` dien 'n paksverlies; `on_loss_detail(sample, repeat_loss)` merk met `repeat_loss` dat 'n heruitsendingstelsel weer verlore is (LADR); herhalende verlies tydens die herstelkoelperiode verminder nie die venster herhaaldelik nie.

`on_timeout(now)` maak in-vlug-baietes leeg, verlaag die venster tot die ondergrens en herontdek. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` hanteer ECN-congestiemarkering; `refund_spurious_loss(byte)` gee vals-geïdentifiseerde paksverlies baietes terug.

### Uitsendingregistrasie en navrae

`on_sent(byte)` registreer die aantal baietes aan die netwerkkaart oorgedra; `on_sent_at(byte, now)` registreer die stuurtydstip gelyktydig vir pacing-berekening; `on_overhead_at` registreer die uitsendvolume insluitend kop-ohere.

`decision(now)` keer 'n `SendDecision` terug:

- `can_send`: of in-vlug-baietes minder is as die venster.
- `pacing_delay`: hoeveel nog wag tot die volgende pacing-tydvenster oopmaak.
- `cwnd`, `inflight`: die tans venster en in-vlug-baietes.
- `burst_byte_max`: eenmalige uitbarstingslimiet, gelyk aan `min(konfigurasielimiet, cwnd)`; `Smooth` trek dit verder in tot 8 KiB. Die roepaar moet steeds die minimum met pad-MTU en stuurkoppelreserves neem.

`pto()` keer 'n heruitsending-tydsverstrekskatting terug; sonder monster is dit 'n sekonde; `pacing_wait_for(byte, now)` keer die wagtyd vir 'n gespesifiseerde aantal baietes terug.

`snapshot()` keer 'n `CongestionSnapshot` terug wat `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` en `state` bevat. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` bied vinnige toegang.

### Modusse

| Modus       | Benadering                                                                                                   | Gebruik                                  |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Skattingsbandbreedte en minimum RTT, roteer met ProbeBw en doen ProbeRtt-vensterverkleinende ondersoeke      | Groot lêers, back-up                     |
| `Smooth`    | Benader die wagtou-vertraaging na 'n tekenwaarde, verfris periodieke basis-RTT                               | Agtergrondbywerkings, video, games       |
| `Balanced`  | Stadige opstart, driedimensionele groeie, RFC 9438 paksverlies-teruggewen (beta = 0.7) en herstelkoelperiode | Standaard algemene                       |
| `Fixed`     | Vaste venster en vaste pacing-tempo                                                                          | Beperkte skakels, deterministiese toetse |

`Highspeed` pas pacing aan op grond van gelewerde bandbreedte, wagtou-vertraagtingradient en paksverlies-helling. As wagtou-vertraaging onder 10 ms is en nie opstel nie, word dit as ewekansige paksverlies hanteer: die venster beweeg nie, pacing kompenseer na `bandbreedte / (1 - verlieskoers)`, limiet +25%; werklike verlies word deur selektiewe heruitsending aangevul. Nadat ISP-tokenbak-afknipping geïdentifiseer is, word die gemeet tempo vasgehou; wanneer die beperking gelig word, word `2x → 4x → 8x` trapsgewys ondersoek.

`Smooth` se wagtou-vertraaging is `rtt - min_rtt - ack_delay`; as dit nie oorskry is nie en paksverlies nie versleg het nie, word die halwering oorslaan; basis-RTT word na 'n 60-sekonde venster verfris. Die eenmalige uitbarstingslimiet is vas op 8 KiB.

`Fixed` negeer die effek van bevestigings en paksverlies op die venster en werk slegs statistiek op; 'n nuwe instansie gebruik die vas tempo uit die konfigurasie, en tydens lopende omskakeling volg dit die huidige pacing-tempo.

### Konfigurasie

| Veld                 | Standaardwaarde | Betekenis                                     |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 baietes  | Aanvanklike venster                           |
| `min_cwnd`           | 2 400 baietes   | Vensterondergrens                             |
| `max_cwnd`           | 64 MiB          | Vensterbo-grens                               |
| `pacing_gain_ppm`    | 1 000 000       | Pacing-voordeel, in een-millionste as eenheid |
| `burst_byte_max`     | 64 KiB          | Eenmalige uitbarstingslimiet                  |
| `target_queue_delay` | 10 ms           | `Smooth` se teken-wagtou-vertraaging          |

In `Fixed`-modus beteken `pacing_gain_ppm` 'n vaste pacing-tempo, gemete in baietes per sekonde, nie 'n voordeel nie. `sanitized()` klem venster en tekenvertraaging binne 'n redelike reeks.

### Kodeer-ontkodeer en getalwerktuie

`CongestionConfig`, `CongestionMode`, `CongestionState` en `CongestionSnapshot` implement [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) se `Encode` en `Decode`. `Duration` word kodeer as mikrosekondes `u64`; modus en status word kodeer as `u8`; onbekende enum-waardes keer 'n fout terug. `SendDecision` en `HighspeedTuning` word slegs plaaslik gebruik en betree nie die lyn-formaat nie.

Die `num`-module bied `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, en gebruik 64-bis vastepuntberekening om sagteware 128-bis deling te vermy; die `time`-module bied `micro`; `MinMax` is 'n O(1)-skuifvenster-ekstreemfilter. Wanneer jy self leweringsbandwydte moet skat, kan jy `DeliveryRateEstimator` en `RateSample`, `PktRateState` direk gebruik.

## Prestasie-evaluasiedetaille

${ ./bench/detail.md }
