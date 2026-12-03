# Viaccestové riadenie prepĺnenia

Poskytuje riadenie prepĺnenia bez I/O, bez alokovania a bez traitových objektov pre každú logickú cestu: vstupom sú ukážky potvrdení, strát paketov a časových vypršaní, výstupom sú okno, pacing a rozhodnutia o odoslaní. Čas prechádza volajúci ako `Instant`, kontrolér nezačína žiadny časovač.

Viaceré cesty toho istého pripojenia majú nezávislé inštancie. Štyri algoritmy sa staticky rozlišujú pomocou `match` a počas behu ich možno prepínať na mieste s prevzatím okna, RTT, bytov v behu a stavu pacing.

## Porovnanie výkonu

${ ./bench/overview.md }

## Použitie a rozhranie

```rust
//! Ukážka odovzdania ukážok potvrdení a strát paketov, spotreby rozhodnutí o odoslaní a prepínania režimu riadenia prepĺnenia na mieste.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Prenosová vrstva hlási jednu ukážku potvrdenia cesty
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Plánovač skúma, či je v danom okamihu možné odosielať a aký je limit jednorazového výboja
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Prepnutie režimu počas behu na mieste, s uchovaním okna, RTT, bytov v behu a stavu pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Udalosť straty paketov spôsobí ustup okna režimu Balanced
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Pri opätovnom prepnutí sa preberie zredukované okno, nie opätovné pomalé štartovanie
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Konštrukcia a prepínanie

`Congestion::new(mode, cfg, now)` vytvorí kontrolér zadaného režimu, `with_default(cfg, now)` použije `Highspeed`, `new_with_tuning` navyše povoľuje zadanie parametrov rýchleho motora, `from_core` obnoví z existujúceho `CoreState`.

`switch_mode(mode, now)` vymení algoritmus na mieste a vráti `SwitchEvent`, ktorý obsahuje predchádzajúci režim, nový režim a prebrané `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` slúžia na skúmanie alebo migráciu interného stavu.

### Vstup udalostí

Pole `AckSample` zahŕňajú `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` a `delivered_time`; `ack_delay` sa odčíta od oneskorenia v rade. `on_ack` odovzdá jedno potvrdenie, `on_ack_with` / `on_ack_rate` môžu priložiť dodatočnú ukážku rýchlosti.

`persistent` v `LossSample` označuje, že obnovovací cyklus ešte nie je uzavretý. `on_loss` odovzdá stratu paketa, `on_loss_detail(sample, repeat_loss)` pomocou `repeat_loss` označí, že preposielaný paket sa stratil opäť (LADR); opakované straty počas obnovovacieho obdobia neznížia okno opakovane.

`on_timeout(now)` vymaže byty v behu, okno klesne na dolnú hranicu a spustí sa nové preskúmanie. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` spracujú značku prepĺnenia ECN, `refund_spurious_loss(byte)` vráti nesprávne označené straty paketov.

### Registrácia odoslania a dotazy

`on_sent(byte)` zaregistruje počet bytov odovzdaných sieťovej karte; `on_sent_at(byte, now)` navyše zaznamená čas odoslania pre výpočet pacing; `on_overhead_at` zaregistruje odoslané množstvo vrátane nákladov hlavičiek.

`decision(now)` vráti `SendDecision`:

- `can_send`: či je počet bytov v behu menší ako okno.
- `pacing_delay`: koľko ešte treba čakať, kým sa otvorí ďalšie okno pacing.
- `cwnd`, `inflight`: aktuálne okno a byty v behu.
- `burst_byte_max`: limit jednorazového výboja, zobrať `min(limit konfigurácie, cwnd)`; `Smooth` ďalej stlmí na 8 KiB. Volajúci si musí ešte vziať minimum s MTU cesty a voľným priestorom odosielacieho radu.

`pto()` vráti odhad časového vypršania preposielania, pri chýbajúcej ukážke je to jedna sekunda; `pacing_wait_for(byte, now)` vráti čas čakania na odoslanie zadaného počtu bytov.

`snapshot()` vráti `CongestionSnapshot`, ktorý obsahuje `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` a `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` poskytujú rýchly prístup.

### Režimy

| Režim       | Prístup                                                                                                | Použitie                                    |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Odhad pásma a minimálne RTT, rotácia podľa ProbeBw a preskúmanie ProbeRtt so znižovaním okna           | veľké súbory, zálohy                        |
| `Smooth`    | Príblíženie oneskorenia v rade k cieľovej hodnote, periodická obnova základného RTT                    | pozadové aktualizácie, video, hry           |
| `Balanced`  | Pomalé štartovanie, kubický rast, ustup pri strate podľa RFC 9438 (beta = 0.7) a obnovovacie chladenie | výber                                       |
| `Fixed`     | Fixné okno a fixná rýchlosť pacing                                                                     | obmedzené prepojenie, deterministické testy |

`Highspeed` podľa odovzdávaného pásma, sklonu oneskorenia v rade a sklonu strát nastavuje pacing. Ak je oneskorenie v rade pod 10 ms a nerastie, spracuje sa ako náhodná strata: okno sa nemení, pacing kompenzuje na `pásmo / (1 - miera strát)`, horná hranica +25 %, skutočné straty doplní selektívne preposielanie. Po rozpoznaní rezania token bucketom ISP sa zamyká nameraná rýchlosť; po zrušení limitácie sa prieskumuje po stupni `2x → 4x → 8x`.

Oneskorenie v rade pre `Smooth` je `rtt - min_rtt - ack_delay`; ak nie je prekročené a straty sa nezhoršujú, preskočí sa polovičné zníženie; základné RTT sa obnoví po 60-sekundovom okne. Limit jednorazového výboja je fixne 8 KiB.

`Fixed` ignoruje vplyv potvrdení a strát na okno, aktualizuje iba štatistiku; nová inštancia používa fixnú rýchlosť z konfigurácie, pri prepnutí počas behu preberá aktuálnu rýchlosť pacing.

### Konfigurácia

| Pole                 | Výchozia hodnota | Význam                                  |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 B         | Počiatočné okno                         |
| `min_cwnd`           | 2 400 B          | Dolná hranica okna                      |
| `max_cwnd`           | 64 MiB           | Horná hranica okna                      |
| `pacing_gain_ppm`    | 1 000 000        | Zisk pacing, v miliónninách             |
| `burst_byte_max`     | 64 KiB           | Limit jednorazového výboja              |
| `target_queue_delay` | 10 ms            | Cieľové oneskorenie v rade pre `Smooth` |

V režime `Fixed` `pacing_gain_ppm` znamená fixnú rýchlosť pacing v bytoch za sekundu, nie zisk. `sanitized()` stlačí okno a cieľové oneskorenie do rozumného rozsahu.

### Kodovanie, dekodovanie a číselné nástroje

`CongestionConfig`, `CongestionMode`, `CongestionState` a `CongestionSnapshot` implementujú `Encode` a `Decode` z [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` sa kóduje ako mikrosekundy `u64`, režim a stav sa kódujú ako `u8`; nedefinované enumeračné hodnoty vrátia chybu. `SendDecision` a `HighspeedTuning` sa používajú len lokálne, nepostupujú do linkového formátu.

Modul `num` poskytuje `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, používa 64-bitovú pevnú desatinnú aritmetiku na vyhnutie sa softvérovému 128-bitovému deleniu; modul `time` poskytuje `micro`; `MinMax` je O(1) filter extrémov v posuvnom okne. Keď potrebujete sami odhadnúť doručovaciu šírku pásma, môžete priamo použiť `DeliveryRateEstimator` a `RateSample`, `PktRateState`.

## Detaily benchmarkov

${ ./bench/detail.md }
