# Multipathträngselskontroll

Tillhandahåller trängselskontroll utan I/O, utan minnesallokering, utan trait-objekt för varje logisk väg: tar in ack-, förlust- och timeoutprov, och producerar fönster, pacing och sändbeslut. Tiden levereras av anroparen som `Instant`; kontrollern startar inga timrar.

Varje väg i samma anslutning håller ett oberoende instans. De fyra algoritmerna dispatchas statiskt med `match`; växling kan ske på plats under körning med arv av fönster, RTT, in-flight-byten och pacing-tillstånd.

## Prestandajämförelse

${ ./bench/overview.md }

## Användning och gränssnitt

```rust
//! Demonstrerar inskick av ack- och förlustprov, konsumtion av sändbeslut och på-plats-växling av trängselskontrollsläge.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Transportlagret rapporterar ett vägackprov
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Schemaläggaren frågar om sändning är möjlig just nu samt övre gräns för enstaka burst
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Växla läge på plats under körning, bevara fönster, RTT, in-flight-byten och pacing-tillstånd
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // En förlusthändelse gör att Balanced-fönstret recederar
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Vid nästa växling ärvas det reducerade fönstret, snarare än att starta om i slow start
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Konstruktion och växling

`Congestion::new(mode, cfg, now)` skapar en kontroller i angivet läge, `with_default(cfg, now)` använder `Highspeed`, `new_with_tuning` anger extra parametrar för höghastighetsmotorn, `from_core` återställer från befintlig `CoreState`.

`switch_mode(mode, now)` byter ut algoritmen på plats och returnerar `SwitchEvent`, innehållande gamla läge, nya läge samt ärvt `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` används för att fråga om eller migrera internt tillstånd.

### Händelseindata

`AckSample` fält omfattar `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` och `delivered_time`; `ack_delay` dras av från köförseningen. `on_ack` skickar in enstaka ack, `on_ack_with` / `on_ack_rate` kan bifoga extra hastighetsprov.

`LossSample` fält `persistent` indikerar att en återhämtningsrunda inte ännu är klar. `on_loss` skickar in förlust, `on_loss_detail(sample, repeat_loss)` markerar att omsändt paket förloras igen med `repeat_loss` (LADR); upprepade förluster under återhämtningskylningsperioden reducerar inte fönstret ytterligare.

`on_timeout(now)` rensar in-flight-byten, sänker fönstret till nedre gränsen och startar om upptäckt. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` hanterar ECN-trängselmärkning, `refund_spurious_loss(byte)` återlevererar felaktigt klassificerade förluster.

### Sändregistrering och förfrågningar

`on_sent(byte)` registrerar antalet byte som skickas till nätverkskortet; `on_sent_at(byte, now)` registrerar även sändtidpunkten för pacing-beräkning; `on_overhead_at` registrerar sändvolym inklusive huvudöverhead.

`decision(now)` returnerar `SendDecision`:

- `can_send`: om in-flight-byten är mindre än fönstret.
- `pacing_delay`: hur länge som återstår till nästa pacing-tidsfönster öppnas.
- `cwnd`, `inflight`: aktuellt fönster och in-flight-byten.
- `burst_byte_max`: övre gräns för enstaka burst, uppsatt till `min(konfigurerad gräns, cwnd)`; `Smooth` stramar ytterligare till 8 KiB. Anroparen måste fortfarande ta minsta värdet med vägens MTU och sändköens tillgängliga utrymme.

`pto()` returnerar uppskattning av omsändningstimeout; en sekund om inga prov finns; `pacing_wait_for(byte, now)` returnerar väntetiden för att sända angivet antal byte.

`snapshot()` returnerar `CongestionSnapshot`, med `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` och `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` erbjuder snabbtillgång.

### Läge

| Läge        | Ansats                                                                                                 | Användningsområde                   |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Uppskattar bandbredd och minsta RTT, roterar enligt ProbeBw och utför ProbeRtt-fönsterreduceringsprobe | Stora filer, backup                 |
| `Smooth`    | Närmar sig målvärd för köförsening, uppdaterar baslinje-RTT periodiskt                                 | Bakgrundsupdate, video, spel        |
| `Balanced`  | Slow start, kubisk tillväxt, RFC 9438 förlustrecedering (beta = 0.7) och återhämtningskylning          | Standardallmänd                     |
| `Fixed`     | Fastställt fönster och fast pacing-hastighet                                                           | Begränsad länk, deterministisk test |

`Highspeed` justerar pacing baserad på levererad bandbredd, köföseningsgradient och förlustluta. När köförseningen är under 10 ms och inte stiger, behandlas det som slumpmässig förlust: fönstret rör sig inte, pacing kompenseras till `bandbredd / (1 - förlustgrad)`, övre gräns +25 %, verkliga förluster täcks av selektiv omsändning. När ISP:s token bucket-clipping upptäcks låses den mätta hastigheten; när hastighetsbegränsningen lyfts utförs stegvis probe enligt `2x → 4x → 8x`.

`Smooth` köförsening beräknas som `rtt - min_rtt - ack_delay`; halvering hoppas över om inte överträd och förlust inte förvärrats. Baslinje-RTT uppdateras efter 60 sekunders fönster. Övre gräns för enstaka burst är fastställd till 8 KiB.

`Fixed` ignorerar ack- och förlusters effekt på fönstret, uppdaterar bara statistik; ny instans använder den fasta hastigheten från konfigurationen, vid körande inskifte används nuvarande pacing-hastighet.

### Konfiguration

| Fält                 | Standardvärde | Betydelse                              |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 byte   | Initialt fönster                       |
| `min_cwnd`           | 2 400 byte    | Fönstrets nedre gräns                  |
| `max_cwnd`           | 64 MiB        | Fönstrets övre gräns                   |
| `pacing_gain_ppm`    | 1 000 000     | Pacing-gevinhet, i enheten en miljedel |
| `burst_byte_max`     | 64 KiB        | Övre gräns för enstaka burst           |
| `target_queue_delay` | 10 ms         | `Smooth` mål för köförsening           |

I `Fixed`-läge anger `pacing_gain_ppm` en fast pacing-hastighet, i enheten byte per sekund, snarare än en gevinhet. `sanitized()` klämmer fönster och målförsening in i rimligt intervall.

### Kodning, dekodering och talverktyg

`CongestionConfig`, `CongestionMode`, `CongestionState` och `CongestionSnapshot` implementerar `Encode` och `Decode` från [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` kodas som mikro `u64`, läge och tillstånd som `u8`; odefinierade enumvärden returnerar fel. `SendDecision` och `HighspeedTuning` används endast lokalt och ingår inte i linjeformat.

Modulen `num` tillhandahåller `mul_div`, `mul_div_ppm`, `mul_div_ns` och `byte_per_sec` med 64-bitars fastkomma-aritmetik för att undvika mjukvarubaserad 128-bitars division; modulen `time` tillhandahåller `micro`; `MinMax` är ett O(1)-glidfönsterfilter för extrema värden. När man själv ska uppskatta leveransbandbredd kan man direkt använda `DeliveryRateEstimator` samt `RateSample` och `PktRateState`.

## Detaljerad prestandaevaluering

${ ./bench/detail.md }
