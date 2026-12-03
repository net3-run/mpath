# Multipath-kongestionseksterning

For hver logisk sti leveres kongestionseksterning uden I/O, allokering eller trait-objekter: input er ack-samples, pakketab og timeout-eksempler; output er vindue, pacing og afsendelsesbeslutning. Tid tilleveres af kalderen som `Instant`; controlleren starter ingen timers.

Flere stier på samme forbindelse holder hver sin uafhængige instans. Fire algoritmer dispatches statisk med `match`; i kørsel kan tilstanden skiftes in-place med arving af vindue, RTT, in-flight bytes og pacing-tilstand.

## Ydeevnesammenligning

${ ./bench/overview.md }

## Anvendelse og grænseflade

```rust
//! Demonstration af indsendelse af ack- og pakketabssamples, forbrug af afsendelsesbeslutninger og in-place skift af kongestionseksterningmodus.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Transportlaget rapporterer en path-ack-sample
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Skeduleren spørger, om der må sendes nu, og for øvre grænse for en enkelt burst
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // In-place skift af modus i kørsel med bevarelse af vindue, RTT, in-flight bytes og pacing-tilstand
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Et pakketab-hændelse får Balanced-vinduet til at backe off
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Ved næste skift arves det reducerede vindue i stedet for ny slow start
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Konstruktion og modusskift

`Congestion::new(mode, cfg, now)` opretter en controller i den angivne modus, `with_default(cfg, now)` bruger `Highspeed`, `new_with_tuning` angiver yderligere parametre for highspeed-motoren, og `from_core` genopretter fra en eksisterende `CoreState`.

`switch_mode(mode, now)` udskifter algoritmen in-place og returnerer en `SwitchEvent`, som indeholder gammel modus, ny modus samt arvede `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight` og `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` bruges til at hente eller migrere intern tilstand.

### Hændelsesinput

`AckSample`'s felter er `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` og `delivered_time`; `ack_delay` fratrækkes køforsinkelsen. `on_ack` indsender en enkelt ack, `on_ack_with` / `on_ack_rate` kan vedhæve yderligere hastighedssamples.

`LossSample`'s `persistent` angiver, at en recoveryrunde stadig ikke er repareret. `on_loss` indsender pakketab; `on_loss_detail(sample, repeat_loss)` markerer med `repeat_loss`, at en retransmitteret pakke er tabt igen (LADR); gentagne pakketab i en recover-cooling periode trækker ikke vinduet ned yderligere.

`on_timeout(now)` nulstiller in-flight bytes, sænker vinduet til minimum og genopstarter utforskning. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` håndterer ECN-kongestionsmarkering; `refund_spurious_loss(byte)` refunderer fejlagtigt registreret pakketab.

### Afsendelsesregistrering og forespørgsler

`on_sent(byte)` registrerer antal bytes overgivet til NIC; `on_sent_at(byte, now)` registrerer samtidig afsendelsestidspunktet til pacing-beregning; `on_overhead_at` registrerer afsendt mængde inklusive header-overhead.

`decision(now)` returnerer `SendDecision`:

- `can_send`: om in-flight bytes er mindre end vinduet.
- `pacing_delay`: hvor længe der skal ventes, før næste pacing-tidsvindue åbnes.
- `cwnd`, `inflight`: aktuelt vindue og in-flight bytes.
- `burst_byte_max`: øvre grænse for en enkelt burst, bestemt som `min(konfigurationsgrænse, cwnd)`; `Smooth` strammer yderligere til 8 KiB. Kalderen skal stadig tage min med path-MTU og afsendeskue-ledig plads.

`pto()` returnerer et estimat af retransmissionstimeout; uden samples er det en sekund. `pacing_wait_for(byte, now)` returnerer den ventetid, der kræves for at afsende angivet antal bytes.

`snapshot()` returnerer `CongestionSnapshot` med `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` og `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` giver hurtig adgang.

### Modus

| Modus       | Tilgang                                                                                   | Brugsområde                             |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Estimerer båndbredde og min RTT, roterer med ProbeBw og udfører ProbeRtt-vinduetstrækning | Større filer, backup                    |
| `Smooth`    | Nærmer køforsinkelse targetværdi, fornyer baseline RTT periodisk                          | Baggrundsopdatering, video, spil        |
| `Balanced`  | Slow start, kubisk tilvækst, RFC 9438 pakketab-backoff (beta = 0.7) og recover-cooling    | Standard/universel                      |
| `Fixed`     | Fast vindue og fast pacing-hastighed                                                      | Begrænsede links, deterministiske tests |

`Highspeed` justerer pacing baseret på leveret båndbredde, køforsinkelsesgradient og pakketabskævhed. Når køforsinkelse er under 10 ms og ikke stiger, behandles tab som tilfældige pakketab: vinduet bevæger sig ikke, pacing kompenseres til `båndbredde / (1 - pakketabsrate)`, øvre grænse +25 %, egentligt tab dækkes af selektiv retransmission. Når ISP-token bucket-trimming identificeres, låses den målte hastighed; når begrænsningen fjernes, udføres trinvis utforskning med `2x → 4x → 8x`.

`Smooth`'s køforsinkelse er `rtt - min_rtt - ack_delay`; når den ikke overstiger grænsen og pakketab ikke forværres, springes halveringen over. Baseline RTT fornyes efter et 60 sekunders vindue. Enkelt burst-grænse er fastsat til 8 KiB.

`Fixed` ignorerer effekten af ack'ere og pakketab på vinduet og opdaterer kun statistik; en ny oprettet instans bruger den faste hastighed fra konfigurationen, ved in-place skift i kørsel vides den aktuelle pacing-hastighed.

### Konfiguration

| Felt                 | Standardværdi | Betydning                       |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bytes  | Initialt vindue                 |
| `min_cwnd`           | 2 400 bytes   | Vinduet nedre grænse            |
| `max_cwnd`           | 64 MiB        | Vinduet øvre grænse             |
| `pacing_gain_ppm`    | 1 000 000     | Pacing-gevinst, i milliontedele |
| `burst_byte_max`     | 64 KiB        | Enkelt burst øvre grænse        |
| `target_queue_delay` | 10 ms         | `Smooth`'s target køforsinkelse |

I `Fixed`-modus angiver `pacing_gain_ppm` en fast pacing-hastighed i bytes pr. sekund, ikke en gevinst. `sanitized()` klemmer vinduer og target-forsinkelse til fornuftige grænser.

### Kodning/dekoding og numeriske værktøjer

`CongestionConfig`, `CongestionMode`, `CongestionState` og `CongestionSnapshot` implementerer `Encode` og `Decode` fra [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` kodes som mikrosekunder `u64`, modus og tilstand kodes som `u8`; udefinerede enum-værdier returnerer fejl. `SendDecision` og `HighspeedTuning` bruges kun lokalt og indgår ikke i wire-formatet.

`num`-modulet leverer `mul_div`, `mul_div_ppm`, `mul_div_ns` og `byte_per_sec` ved hjælp af 64-bit fasttalaritmetik for at undgå softwarebaseret 128-bit division; `time`-modulet leverer `micro`; `MinMax` er et O(1) glidende-vindue-ekstremværdifilter. Når du skal estimere leveringsbåndbredde selv, kan du direkte bruge `DeliveryRateEstimator` sammen med `RateSample` og `PktRateState`.

## Detaljer for ydeevnevurdering

${ ./bench/detail.md }
