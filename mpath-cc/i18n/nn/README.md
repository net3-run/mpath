# Múltipelveka-tretthetskontroll

Gjev tretthetskontroll utan I/O, utan allokering og utan trait-objekt for kvar logisk veka: inngang av stadfestings-, pakkeltap- og timeout-prøver, utgang av vindauge, pacing og sendingsslag. Tid vert send inn av kallar som `Instant`; kontrolleren startar ikkje timer.

Same connection’s multiple paths each hold an independent instance. The four algorithms use `match` for static dispatch; during runtime, they can switch in place while inheriting window, RTT, bytes in flight, and pacing state.

## Yttingsjamføring

${ ./bench/overview.md }

## Bruk og grenseflate

```rust
//! Demonstrerer innsending av stadfestings- og pakkeltapspørvar, konsumering av sendingsslag og skifte av tretthetskontrollmodus på staden.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Transportlaget rapporterer ei veka-stadfestingsprøve
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Planleggjaren spør om ein kan sende no og om øvre burst-grense
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Skift modus på staden under kjøring, verne vindauge, RTT, in-flight-byte og pacing-status
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Pakkeltapspørvar får Balanced-vindauget til å trekke seg
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Ved neste skifte vert det reduserte vindauget overta, ikkje ny saktestart
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Oppbygging og skifte

`Congestion::new(mode, cfg, now)` lagar ein kontroller i den oppgitte modusen, `with_default(cfg, now)` brukar `Highspeed`, `new_with_tuning` angir i tillegg parameterar for høgastartmotoren og `from_core` gjenoppretter frå ein eksisterande `CoreState`.

`switch_mode(mode, now)` erstattar algoritmen på staden og gjev attende `SwitchEvent` som inneheld gamal modus, ny modus og overta `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight` og `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` vert brukte til å slå opp eller migrere intern status.

### Hendingssignal

Felta i `AckSample` inkluderer `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` og `delivered_time`; `ack_delay` vert trekt frå køforsinkinga. `on_ack` sendar inn éin stadfesting, medan `on_ack_with` / `on_ack_rate` kan førebu ekstra rasktast-prøver.

`persistent` i `LossSample` viser at éin gjenopprettingssikling enno ikkje er luga. `on_loss` sendar inn pakkeltap, og `on_loss_detail(sample, repeat_loss)` markerer med `repeat_loss` at eit gjenutsendt pakke er tappet att (LADR); gjentatte pakkeltap i avkjølingsperioden for gjenoppretting senkar ikkje vindauget yttarlegare.

`on_timeout(now)` tømmer in-flight-byte, senkar vindauget til nedre grense og startar på nytt å utforske. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` handterer ECN-tretthetsmerkar, og `refund_spurious_loss(byte)` gjev attende feilaktig identifiserte pakkeltap.

### Registrering og spørjering av sending

`on_sent(byte)` registrerer talet på byte overlevert til nettverkskortet; `on_sent_at(byte, now)` noterer òg sendingstidspunktet, til bruk i pacing-utrekning; `on_overhead_at` registrerer sending inkludert overhalskostnad.

`decision(now)` gjev attende `SendDecision`:

- `can_send`: om in-flight-byte er mindre enn vindauget.
- `pacing_delay`: kor lenge ein må vente før neste pacing-vindauge opnar.
- `cwnd`, `inflight`: gjeldande vindauge og in-flight-byte.
- `burst_byte_max`: øvre grense for éin burst, sett til `min(oppsettsgrense, cwnd)`; `Smooth` strengjer vidare ned til 8 KiB. Kallaren må likevel tekje minste av veka-MTU og restkapasitet i sendinga.

`pto()` gjev estimert gjenutsendingstimeout, éin sekund utan prøver; `pacing_wait_for(byte, now)` gjev ventetida for å sende oppgitte byte.

`snapshot()` gjev `CongestionSnapshot` med `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` og `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` gjev rask tilgang.

### Modus

| Modus       | Tankegong                                                                                     | Bruksområde                            |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Estimerer båndbreidde og minste RTT, rotiserer med ProbeBw og utfører ProbeRtt-vindaugekorte  | Store filar, sikkerheitskopiar         |
| `Smooth`    | Nærmar køforsinkinga opp mot målverdi, oppfrisker basis-RTT periodisk                         | Bakgrunnsoppdateringar, video, spel    |
| `Balanced`  | Saktestart, kubisk vekst, RFC 9438 pakkeltap-trekkje (beta = 0.7) og gjenopprettingsavkjøling | Standard, allmennt                     |
| `Fixed`     | Fast vindauge og fast pacing-rate                                                             | Begrensa lenke, deterministiske testar |

`Highspeed` justerer pacing basert på levert båndbreidde, køforsinking-gradient og pakkeltap-helling. Når køforsinkinga er under 10 ms og ikkje aukar, vert det handtert som tilfelle pakkeltap: vindauget held seg, pacing kompenserer til `båndbreidde / (1 - taprate)`, med øvre grense +25 %; verkeleg tap vert dekt av selektiv gjenutsending. Når ISP-toknbruk-kutt er identifisert, låst ein den målte rasktast, og når rasktastleng er fjernad, utførst ein trappetrinn-utforsking etter `2x → 4x → 8x`.

Køforsinkinga i `Smooth` er `rtt - min_rtt - ack_delay`; når denne ikkje overstig og pakkeltap ikkje forverrar seg, vert halveringa hoppa over. Basis-RTT vert oppfriska etter eit 60 sek. vindauge. Burst-grensa er fastsett til 8 KiB.

`Fixed` ignorerer påverknaden frå stadfestingar og pakkeltap på vindauget og oppdaterer berre statistikk; nye instansar brukar den faste rasktast i oppsettet, medan skifte under kjøring tek i bruk gjeldande pacing-rate.

### Oppsett

| Felt                 | Standardverdi | Tyding                       |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 byte   | Innleiarvindauge             |
| `min_cwnd`           | 2 400 byte    | Nedre vindaugegrense         |
| `max_cwnd`           | 64 MiB        | Øvre vindaugegrense          |
| `pacing_gain_ppm`    | 1 000 000     | Pacing-tap, i milliondelar   |
| `burst_byte_max`     | 64 KiB        | Burst-grense pr. gang        |
| `target_queue_delay` | 10 ms         | Målkøforsinking for `Smooth` |

I `Fixed`-modus står `pacing_gain_ppm` for fast pacing-rate i byte per sekund, ikkje tap. `sanitized()` klammer vindauge og målfordring inn i eigna rekkjear.

### Inndata/utdata og tallverktøy

`CongestionConfig`, `CongestionMode`, `CongestionState` og `CongestionSnapshot` implementerer `Encode` og `Decode` frå [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` koder til mikrosekund `u64`, modus og status til `u8`; udefinierte enum-verdiar gjev feil. `SendDecision` og `HighspeedTuning` vert berre brukte lokalt og kjem ikkje inn i linjeformatet.

Modulen `num` tilbyr `mul_div`, `mul_div_ppm`, `mul_div_ns` og `byte_per_sec`, og brukar 64-bit fastpuktkalkyl for å unngå 128-bit divisjon i programvare; modulen `time` tilbyr `micro`; `MinMax` er eit O(1) glidande-vindusfilter for ekstremverdiar. Når ein skal estimere leveringsbåndbreidd på eiga hand, kan ein direkte bruke `DeliveryRateEstimator` og `RateSample`, `PktRateState`.

## Detaljar om yttingsvurdering

${ ./bench/detail.md }
