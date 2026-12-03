# Mestippscongestjonskontroll

Gir hver logisk bane congestjonskontroll uten I/O, uten allokering og uten trait-objekter: inndata er bekreftelses-, pakktaps- og tidsutløpssamples, utdata er vindu, pacing og sendebeslutning. Tid overføres av kalleren som `Instant`; kontrolleren starter ingen tidtakkere.

Flere baner i samme tilkobling holder hver sin uavhengige instans. Fire algoritmer dispatches statisk med `match`; under kjøring kan man skifte på plass og arve vindu, RTT, byte i gang og pacing-tilstand.

## Ytlessammenligning

${ ./bench/overview.md }

## Bruk og grensesnitt

```rust
//! Demonstrerer innsending av bekreftelses- og pakktapssamples, forbruk av sendebeslutninger og skifting av congestjonskontrollmodus på plass.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Transportsjiktet rapporterer en banebekreftelses-sample
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Skeduleren spør om om sending er tillatt nå og maks burst per batch
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Skifter modus på plass under kjøring, bevarer vindu, RTT, byte i gang og pacing-tilstand
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Pakktap får Balanced-vinduet til å redusere seg
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Ved neste skift arves det reduserte vinduet i stedet for ny sakte start
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Konstruksjon og skift

`Congestion::new(mode, cfg, now)` oppretter en kontroller i angitt modus, `with_default(cfg, now)` bruker `Highspeed`, `new_with_tuning` spesifiserer ekstra parametre for høyhastighetsmotoren, `from_core` gjenoppretter fra eksisterende `CoreState`.

`switch_mode(mode, now)` bytter algoritme på plass og returnerer `SwitchEvent` med gammel modus, ny modus og arvede `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` brukes til å hente eller flytte intern tilstand.

### Hendinger som inndata

Feltene i `AckSample` er `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` og `delivered_time`; `ack_delay` trekkes fra køforsinkelse. `on_ack` sender inn én bekreftelse, `on_ack_with` / `on_ack_rate` kan legge til ekstra ratasamples.

`LossSample` sin `persistent` indikerer at en gjenopprettingsrunde fortsatt ikke er løst. `on_loss` sender inn pakktap, `on_loss_detail(sample, repeat_loss)` markerer med `repeat_loss` at en resendt pakke ble tapt igjen (LADR); gjentatt tap under gjenopprettingsavkjølingsperiode reduserer ikke vinduet ytterligere.

`on_timeout(now)` rydder byte i gang, senker vinduet til nedre grense og starter ny oppdagelse. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` håndterer ECN-congestjonsmarkeringer, `refund_spurious_loss(byte)` tilbakefører feilaktig identifiserte tapte pakker.

### Senderegistrering og spørring

`on_sent(byte)` registrerer antall byte som overleveres til nettverkskortet; `on_sent_at(byte, now)` registrerer også sendetidspunkt for pacing-beregning; `on_overhead_at` registrerer sendemengde inkludert header-overhead.

`decision(now)` returnerer `SendDecision`:

- `can_send`: om byte i gang er mindre enn vinduet.
- `pacing_delay`: hvor lenge man må vente før neste pacing-tidsvindue åpner.
- `cwnd`, `inflight`: gjeldende vindu og byte i gang.
- `burst_byte_max`: maks burst per gang, satt til `min(konfigurasjonsgrense, cwnd)`; `Smooth` strammer ytterligere til 8 KiB. Kalleren må fortsatt ta minste av bane-MTU og sendekøens ledig kapasitet.

`pto()` returnerer estimert resendtimeout; ett sekund ved mangel på samples. `pacing_wait_for(byte, now)` returner ventetid for å sende angitt antall byte.

`snapshot()` returnerer `CongestionSnapshot` med `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` og `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` har direkte aksess.

### Moduser

| Modus       | Tilnærming                                                                                     | Bruksområde                                |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Estimerer båndbredde og min RTT, roterer med ProbeBw og utfører ProbeRtt vindureduksjonsprobe  | Store filer, sikkerhetskopier              |
| `Smooth`    | Køforsinkelse konvergerer mot målverdi, periodisk oppdaterer baseline RTT                      | Bakgrunnsoppdateringer, video, spill       |
| `Balanced`  | Sakte start, kubisk vekst, RFC 9438 pakktapsreduksjon (beta = 0.7) og gjenopprettingsavkjøling | Standard allround                          |
| `Fixed`     | Fast vindu og fast pacing-rat                                                                  | Begrensede kanaler, deterministiske tester |

`Highspeed` justerer pacing basert på leveringsbåndbredde, køforsinkelsetrinn og pakktapsgradient. Når køforsinkelse er under 10 ms og ikke stiger, behandles det som tilfeldig pakktap: vinduet uendret, pacing kompenserer til `båndbredde / (1 - taprate)`, maks +25 %, ekte tap dekkes av selektiv resend. Ved gjenkjenning av ISP-token-bucket-avklipp låses den målte raten; når begrensningen oppheves utføres trappetrinn `2x → 4x → 8x`.

`Smooth` sin køforsinkelse er `rtt - min_rtt - ack_delay`; hvis ikke overskredet og tap ikke forverret skilles halvering over; baseline RTT oppdateres etter 60 sekunders vindu. Maks burst per gang er fastsatt til 8 KiB.

`Fixed` ignorerer påvirkning av bekreftelser og pakktap på vinduet, oppdaterer bare statistikk; ny opprettet instans bruker fast rat fra konfigurasjon, ved skift under kjøring videreføres gjeldende pacing-rat.

### Konfigurasjon

| Felt                 | Standardverdi | Betydning                        |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 byte   | Initialt vindu                   |
| `min_cwnd`           | 2 400 byte    | Vindunedre grense                |
| `max_cwnd`           | 64 MiB        | Vinduperre grense                |
| `pacing_gain_ppm`    | 1 000 000     | Pacing-gevinst, i milliondeler   |
| `burst_byte_max`     | 64 KiB        | Maks burst per gang              |
| `target_queue_delay` | 10 ms         | Mål for køforsinkelse i `Smooth` |

I `Fixed`-modus betyr `pacing_gain_ppm` en fast pacing-rat i byte per sekund, ikke en gevinst. `sanitized()` klemmer vindu og målforsinkelse til rimelige verdier.

### Seriering og numeriske verktøy

`CongestionConfig`, `CongestionMode`, `CongestionState` og `CongestionSnapshot` implementerer `Encode` og `Decode` fra [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` kodes som mikrosekunder `u64`, modus og tilstand kodes som `u8`; ukjente enum-verdier gir feil. `SendDecision` og `HighspeedTuning` brukes kun lokalt og inngår ikke i linjeformat.

`num`-modulen tilbyr `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec` og bruker 64-bits fastpunktaritmetikk for å unngå programvarebasert 128-bits divisjon; `time`-modulen tilbyr `micro`; `MinMax` er et O(1) glidende vindu-ekstremverdifilter. Når du selv må estimere leveringsbåndbredde, kan du direkte bruke `DeliveryRateEstimator` sammen med `RateSample` og `PktRateState`.

## Ytelsesmålingsdetaljer

${ ./bench/detail.md }
