# Vícecestné řízení kongesce

Pro každou logickou cestu nabízí řízení kongesce bez I/O, bez alokace a bez objektů trait: vstupem jsou vzorky potvrzení, ztrát a časových vypršení, výstupem okno, pacing a rozhodnutí o odeslání. Čas volající předává jako `Instant`, kontrolér neespouští žádné časovače.

Více cest v jednom spojení drží nezávislé instance. Čtyři algoritmy se staticky rozdělují pomocí `match`, v běhu lze přepínat in place a zdědit okno, RTT, in-flight bajty a stav pacingu.

## Srovnání výkonu

${ ./bench/overview.md }

## Použití a rozhraní

```rust
//! Ukázka odesílání vzorků potvrzení a ztrát, spotřeby rozhodnutí o odeslání a in-place přepnutí režimu řízení kongesce.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Transportní vrstva nahraje jeden vzorek potvrzení cesty
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Rozvrhoval septeje, zda lze právě odesílat a jaký je maximální limit jedné dávky
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // In-place přepnutí režimu v běhu, zachování okna, RTT, in-flight bajtů a stavu pacingu
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Událost ztráty balíčku způsobí ústup okna režimu Balanced
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Při dalším přepnutí se zdědí zmenšené okno, nikoli nový pomalý start
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Konstrukce a přepínání

`Congestion::new(mode, cfg, now)` vytvoří kontrolér v daném režimu, `with_default(cfg, now)` použije `Highspeed`, `new_with_tuning` navíc zadá parametry vysokorychlostního engine, `from_core` obnoví z existujícího `CoreState`.

`switch_mode(mode, now)` in place vymění algoritmus a vrátí `SwitchEvent`, který obsahuje starý režim, nový režim a zděděné `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` slouží ke konzultaci nebo migraci vnitřního stavu.

### Vstup událostí

Pole `AckSample` zahrnují `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` a `delivered_time`; `ack_delay` se odečte z zpoždění fronty. `on_ack` odešle jedno potvrzení, `on_ack_with` / `on_ack_rate` mohou přiložit další vzorek rychlosti.

`persistent` u `LossSample` znamená, že kolo zotavení stále není vyřešeno. `on_loss` odešle ztrátu, `on_loss_detail(sample, repeat_loss)` pomocí `repeat_loss` označí, že přeodeslaný balíček byl opět ztracen (LADR); opakovaná ztráta během ochlazovacího období po zotavení nezmenšuje okno opakovaně.

`on_timeout(now)` vyčistí in-flight bajty, okno klesne na spodní limit a nastane nové prozkoumávání. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` zpracovávají značku ECN kongesce, `refund_spurious_loss(byte)` vrací chybově označenou ztrátu.

### Registrace a dotazy odesílání

`on_sent(byte)` zaregistruje počet bajtů předaných síťové kartě; `on_sent_at(byte, now)` zároveň zaeviduje okamžik odeslání pro výpočet pacingu; `on_overhead_at` zaregistruje odeslané množství včetně přenosové nadbytečnosti.

`decision(now)` vrátí `SendDecision`:

- `can_send`: zda jsou in-flight bajty menší než okno.
- `pacing_delay`: kolik čekat do otevření příštího časového okna pacingu.
- `cwnd`, `inflight`: aktuální okno a in-flight bajty.
- `burst_byte_max`: limit jednoho burstu, bere se `min(konfigurační limit, cwnd)`; `Smooth` dále zpřísní na 8 KiB. Volající stále musí vzít minimum s MTU cesty a volnou kapacitou odesílací fronty.

`pto()` vrátí odhad časového vypršení pro přeodeslání, při absenci vzorků je to jedna sekunda; `pacing_wait_for(byte, now)` vrátí dobu čekání pro odeslání zadaného počtu bajtů.

`snapshot()` vrátí `CongestionSnapshot` s `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` a `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` nabízejí rychlý přístup.

### Režimy

| Režim       | Přístup                                                                                          | Použití                                |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Odhad przepustwości a minimálního RTT, rotace dle ProbeBw a sonda ProbeRtt pro snížení okna      | Velké soubory, zálohy                  |
| `Smooth`    | Přiblížení zpoždění fronty k cílové hodnotě, periodická obnova referenčního RTT                  | Pozadní aktualizace, video, hry        |
| `Balanced`  | Pomalý start, kubický růst, ústup při ztrátě dle RFC 9438 (beta = 0.7) a ochlazování po zotavení | Výchozí univerzální                    |
| `Fixed`     | Pevné okno a pevná rychlost pacingu                                                              | Omezené spojení, deterministické testy |

`Highspeed` upravuje pacing podle odevzdané przepustwości, gradientu zpoždění fronty a sklonu ztrát. Pokud zpoždění fronty pod 10 ms a neklesá, zpracovává se jako náhodná ztráta: okno se nehýbe, pacing se kompenzuje na `przepustwość / (1 - ztráta)`, strop +25 %, skutečná ztráta se dokládá selektivním přeodesláním. Po rozpoznání ořezu token bucketem ISP se zamkne naměřená rychlost; po uvolnění limitu se prozkoumává po stupních `2x → 4x → 8x`.

Zpoždění fronty u `Smooth` je `rtt - min_rtt - ack_delay`; pokud nepřekročilo limit a ztráty se nezhoršily, přeskočí se halving; referenční RTT se obnoví po 60s okně. Limit jednoho burstu je pevně 8 KiB.

`Fixed` ignoruje vliv potvrzení a ztrát na okno, jen aktualizuje statistiku; nová instance používá pevnou rychlost z konfigurace, při přepnutí v běhu přebírá aktuální rychlost pacingu.

### Konfigurace

| Pole                 | Výchozí hodnota | Význam                                   |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bajtů    | Počáteční okno                           |
| `min_cwnd`           | 2 400 bajtů     | Spodní limit okna                        |
| `max_cwnd`           | 64 MiB          | Horní limit okna                         |
| `pacing_gain_ppm`    | 1 000 000       | Zesílení pacingu, v jednotkách na milion |
| `burst_byte_max`     | 64 KiB          | Limit jednoho burstu                     |
| `target_queue_delay` | 10 ms           | Cílové zpoždění fronty u `Smooth`        |

V režimu `Fixed` znamená `pacing_gain_ppm` pevnou rychlost pacingu v bajtech za sekundu, nikoli zesílení. `sanitized()` zašpendlí okno a cílové zpoždění do rozumného rozsahu.

### Kódování a numerické nástroje

`CongestionConfig`, `CongestionMode`, `CongestionState` a `CongestionSnapshot` implementují `Encode` a `Decode` z [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` se kóduje jako mikrosekundové `u64`, režim a stav jako `u8`; nedefinovaná čísla výčtu vrací chybu. `SendDecision` a `HighspeedTuning` se používají jen lokálně, nezačleňují se do linkového formátu.

Modul `num` poskytuje `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec` a používá 64bitovou aritmetiku s pevnou řádovou čárkou, aby se vyhnul softwarovému 128bitovému dělení; modul `time` poskytuje `micro`; `MinMax` je O(1) filtr extrémů klouzavého okna. Když potřebujete sami odhadnout doručovací šířku pásma, můžete přímo použít `DeliveryRateEstimator` spolu s `RateSample` a `PktRateState`。

## Detail vyhodnocení výkonu

${ ./bench/detail.md }
