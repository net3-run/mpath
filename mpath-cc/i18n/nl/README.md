# Multipath congestiecontrole

Congestiecontrole voor elk logisch pad, zonder I/O, zonder allocaties en zonder trait-objecten: invoer van bevestigings-, verlies- en time-outstaalken, uitvoer van venster, pacing en zendbeslissingen. De tijd wordt door de aanroeper als `Instant` overgedragen; de controller start geen timers.

Meerdere pads van dezelfde verbinding hebben elk een onafhankelijk instantie. De vier algoritmen worden via `match` statisch gedispatcht; tijdens de draai kan in-place geschakeld worden met overerving van venster, RTT, in-flight bytes en pacing-status.

## Prestatievergelijking

${ ./bench/overview.md }

## Gebruik en interface

```rust
//! Demo: bevestigings- en verliesstaalken indienen, zendbeslissingen verwerken en de congestiecontrolemodus in-place schakelen.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Transportlaag rapporteert één padbevestigingstaal
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Scheduler raadpleegt of er nu geïnd kan worden en de bovenlimgrens voor een enkele burst
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // In-place modusschakel tijdens de draai, venster, RTT, in-flight bytes en pacing-status behouden
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Verliesgebeurtenis zorgt voor vensterterugtrek in Balanced
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Bij herhaalde schakeling wordt het gereduceerde venster overerfd, geen nieuwe slow start
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Constructie en schakelen

`Congestion::new(mode, cfg, now)` maakt een controller aan voor de opgegeven modus; `with_default(cfg, now)` gebruikt `Highspeed`; `new_with_tuning` specificeert additionele highspeed-engineparameters; `from_core` herstelt vanuit een bestaande `CoreState`.

`switch_mode(mode, now)` vervangt het algoritme in-place en geeft een `SwitchEvent` terug met de oude modus, de nieuwe modus en de over erfde `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` dienen om interne status op te vragen of over te brengen.

### Invoer van gebeurtenissen

Velden van `AckSample` omvatten `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` en `delivered_time`; `ack_delay` wordt van de wachtrijvertraging afgetrokken. `on_ack` dient een enkele bevestiging in; `on_ack_with` / `on_ack_rate` kunnen een extra ratetaal meenemen.

`persistent` in `LossSample` geeft aan dat een herstelronde nog niet is verholpen. `on_loss` dient verlies in; `on_loss_detail(sample, repeat_loss)` markeert herhaald verlies van een herzend pakket (LADR) met `repeat_loss`; herhaald verlies tijdens de herstelkoelperiode trekt het venster niet opnieuw in.

`on_timeout(now)` wist de in-flight bytes, laat het venster zakken naar de ondergrens en herstart de probe. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` verwerkt ECN-congestiemarkeringen; `refund_spurious_loss(byte)` geeft vals aangeduid verlies terug.

### Zendregistratie en opvragen

`on_sent(byte)` registreert het aantal bytes doorgegeven aan de netwerkadapter; `on_sent_at(byte, now)` noteert tegelijkertijd de zendtijd voor de pacing-berekening; `on_overhead_at` registreert de zendhoeveelheid inclusief headeroverhead.

`decision(now)` geeft een `SendDecision` terug:

- `can_send`: of de in-flight bytes kleiner zijn dan het venster.
- `pacing_delay`: hoe lang nog gewacht moet worden tot het volgende pacing-tijdvenster opent.
- `cwnd`, `inflight`: huidig venster en in-flight bytes.
- `burst_byte_max`: maximum voor een enkele burst, berekend als `min(configuratiegrens, cwnd)`; `Smooth` verstrekt dit verder naar 8 KiB. De aanroeper moet nog steeds de minimumwaarde nemen met pad-MTU en resterende zendwachtrij.

`pto()` geeft een schatting van de herzend-time-out terug; zonder staal is dit één seconde. `pacing_wait_for(byte, now)` geeft de wachttijd terug om het opgegeven aantal bytes te zenden.

`snapshot()` geeft een `CongestionSnapshot` terug met `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` en `state`. Voor `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` is er directe toegang.

### Modi

| Modus       | Benadering                                                                                | Toepassing                             |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Banderbreedte- en minimale RTT-schatting, ProbeBw-rotatie en ProbeRtt-vensterdaling       | Bestanden, back-ups                    |
| `Smooth`    | Wachtrijvertraging op doelfwaarde regelen, periodiek de basis-RTT vernieuwen              | Achtergrondupdates, video, spellen     |
| `Balanced`  | Slow start, kubiekse groei, RFC 9438 verlies-terugtrek (beta = 0.7) en herstelkoelperiode | Standaard, algemeen                    |
| `Fixed`     | Vast venster en vaste pacing-snelheid                                                     | Beperkte links, deterministische tests |

`Highspeed` past pacing aan op basis van geleverde bandbreedte, wachtrijvertraging-gradiënt en verlieshelling. Als de wachtrijvertraging onder de 10 ms blijft en niet toeneemt, wordt het als willekeurig verlies behandeld: het venster blijft staan, pacing compenseert naar `bandbreedte / (1 - verliesratio)`, max +25%; écht verlies wordt aangevuld door selectieve herzending. Na detectie van ISP-tokenbucket-capping wordt de gemeten snelheid vergrendeld; bij opheffing van de limiet wordt gestadig geëxploreerd via `2x → 4x → 8x`.

De wachtrijvertraging voor `Smooth` is `rtt - min_rtt - ack_delay`; overschrijdt de limiet niet en verslechterd het verlies niet, dan wordt de halvering overgeslagen. De basis-RTT wordt na een 60-secondenvenster vernieuwd. De burstgrens is vast 8 KiB.

`Fixed` negeert de invloed van bevestigingen en verlies op het venster en werkt alleen de statistiek bij. Een nieuw instantie gebruikt de vaste snelheid uit de configuratie; bij inschakelen tijdens de draai wordt de huidige pacing-snelheid behouden.

### Configuratie

| Veld                 | Standaard    | Betekenis                            |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bytes | Startvenster                         |
| `min_cwnd`           | 2 400 bytes  | Vensterondergrens                    |
| `max_cwnd`           | 64 MiB       | Vensterbovengrens                    |
| `pacing_gain_ppm`    | 1 000 000    | Pacing-winst, in ppm                 |
| `burst_byte_max`     | 64 KiB       | Maximale burst in één keer           |
| `target_queue_delay` | 10 ms        | Doelwachtrijvertraging voor `Smooth` |

In `Fixed`-modus staat `pacing_gain_ppm` voor de vaste pacing-snelheid in bytes per seconde, niet voor een winstfactor. `sanitized()` klemt venster en doelfvertraging binnen een redelijk bereik.

### Codec en getalstools

`CongestionConfig`, `CongestionMode`, `CongestionState` en `CongestionSnapshot` implementeren `Encode` en `Decode` van [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` wordt gecodeerd als microseconden `u64`; modus en status als `u8`; ongedefinieerde enumwaarden geven een fout. `SendDecision` en `HighspeedTuning` worden alleen lokaal gebruikt en komen niet in het lineair formaat.

Het `num`-module biedt `mul_div`, `mul_div_ppm`, `mul_div_ns` en `byte_per_sec`, met 64-bits fixed-point-aritmetiek om software 128-bits divisie te vermijden; het `time`-module biedt `micro`; `MinMax` is een O(1) glijdvenster-extreemfilter. Als je de leveringsbandbreedte zelf moet schatten, kun je rechtstreeks gebruikmaken van `DeliveryRateEstimator` en `RateSample`, `PktRateState`.

## Prestatietestdetails

${ ./bench/detail.md }
