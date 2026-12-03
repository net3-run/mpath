# Večpotni nadzor zamašitve

Vsaki logični poti zagotavlja nadzor zamašitve brez I/O, brez alokacij in brez trait predmetov: vnosi potrditve, izgube paketov in vzorce časa mirovanja, izloži okno, pacing ter odločitve o pošiljanju. Čas povzame klicatelj prek `Instant`, krmilnik ne zažene časovnika.

Več potev v isti povezavi vsaka drži neodvisno instanco. Štirje algoritmi se s `match` statično usmerjajo, v tekočem delovanju pa se lahko na mestu preklopijo, pri čemer se prevzamejo okno, RTT, bajti v letu in stanje pacing.

## Primerjava zmogljivosti

${ ./bench/overview.md }

## Uporaba in vmesnik

```rust
//! Demonstracija oddaje potrditev in vzorcev izgube paketov, porabe odločitev o pošiljanju ter preklopa načina nadzora zamašitve na mestu.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Prenosna plast javi en vzorec potrditve poti
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Razporejevalnik povprašuje, ali je trenutno mogoče pošiljati, in zgornjo mejo posameznega izbruha
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // V tekočem delovanju preklop načina na mestu, ohranitev okna, RTT, bajtov v letu in stanja pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Dogodek izgube paketov povzroči umik okna Balanciranega
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Ob ponovnem preklopu se prevzame zmanjšano okno, namesto da se znova zažene počasen zagon
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Konstruiranje in preklop

`Congestion::new(mode, cfg, now)` ustvari krmilnik za določeni način, `with_default(cfg, now)` uporabi `Highspeed`, `new_with_tuning` dodatno določi parametre hitrega motorja, `from_core` pa obnovi iz obstoječega `CoreState`.

`switch_mode(mode, now)` zamenja algoritem na mestu in vrne `SwitchEvent`, ki vsebuje star način, nov način ter podedovane `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` se uporabljajo za povpraševanje ali selitev notranjega stanja.

### Vnos dogodkov

Polja `AckSample` vključujejo `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` in `delivered_time`; `ack_delay` se odšteje iz zakasnitve v vrsti. `on_ack` odda posamično potrditev, `on_ack_with` / `on_ack_rate` pa lahko priložita dodatne vzorce hitrosti.

`persistent` v `LossSample` označuje, da en krog povračanja še ni odpravil izgube. `on_loss` odda izgubo paketov, `on_loss_detail(sample, repeat_loss)` pa s `repeat_loss` označi ponovno izgubo ponovljenega paketa (LADR); ponovljene izgube v hladnem obdobju povračanja ne zmanjšajo okna dvakrat.

`on_timeout(now)` počisti bajte v letu, zmanjša okno na spodnjo mejo in znova sproži raziskovanje. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` obravnava oznake zamašitve ECN, `refund_spurious_loss(byte)` pa vrne napačno ugotovljeno izgubo.

### Registriranje pošiljanja in povpraševanje

`on_sent(byte)` zabeleži število bajtov, predanih mrežni kartici; `on_sent_at(byte, now)` hkrati zabeleži trenutek pošiljanja za izračun pacing; `on_overhead_at` zabeleži količino pošiljanja vključno z nadgradbenim prometom glave.

`decision(now)` vrne `SendDecision`:

- `can_send`: ali so bajti v letu manjši od okna.
- `pacing_delay`: koliko časa je treba še čakati do odprtja naslednjega pacing okna.
- `cwnd`, `inflight`: trenutno okno in bajti v letu.
- `burst_byte_max`: zgornja meja posameznega izbruha, določena z `min(maksimalna vrednost iz konfiguracije, cwnd)`; `Smooth` dodatno zoži na 8 KiB. Klicatelj mora še vedno vzeti najmanjšo vrednost med MTU poti in prosto kapaciteto vrste pošiljanja.

`pto()` vrne oceno časa mirovanja za ponovno pošiljanje, pri odsotnosti vzorcev eno sekundo; `pacing_wait_for(byte, now)` vrne čas čakanja za pošiljanje določene število bajtov.

`snapshot()` vrne `CongestionSnapshot` z `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` in `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` omogočajo hiter dostop.

### Načini

| Način        | Koncept                                                                                                    | Namen                                        |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed`  | Ocena pasovne širine in najmanjšega RTT, vrtenje po ProbeBw ter zmanjšanje okna za raziskovanje ProbeRtt   | Velike datoteke, varnostne kopije            |
| `Smooth`     | Zakasnitev v vrsti se približuje ciljni vrednosti, občasno osveževanje osnovnega RTT                       | Ozadna posodobitev, video, igre              |
| `Balanciran` | Počasen zagon, kubična rast, umik pri izgubi paketov po RFC 9438 (beta = 0.7) in hladno obdobje povračanja | Privzeti splošen                             |
| `Fiksno`     | Fiksno okno in fiksna pacing hitrost                                                                       | Omejena povezava, deterministično testiranje |

`Highspeed` uravnava pacing glede na izročeno pasovno širino, naklon zakasnitve v vrsti in naklon izgube paketov. Če je zakasnitev v vrsti pod 10 ms in se ne povečuje, se obravnava kot naključna izguba: okno ostane nespremenjeno, pacing se kompenzira na `pasovna širina / (1 - stopnja izgube)`, zgornja meja +25 %, dejanske izgube pa dopolni selektivno ponovno pošiljanje. Ko se prepozna omejevanje s strani ponudnika prek token-bucket, se zaklene izmerjena hitrost; ob sprostitvi omejitve se raziskuje po stopnjah `2x → 4x → 8x`.

Zakasnitev v vrsti pri `Smooth` je `rtt - min_rtt - ack_delay`; če ni presežka in izguba se ni poslabšala, se preskoči zmanjšanje za polovico; osnovni RTT se osveži po 60-sekundnem oknu. Zgornja meja posameznega izbruha je fiksno 8 KiB.

`Fiksno` ignorira vpliv potrditev in izgube paketov na okno, posodablja le statistiko; nova instanca uporabi fiksno hitrost iz konfiguracije, ob preklopu v tekočem delovanju pa ohrani trenutno pacing hitrost.

### Konfiguracija

| Polje                | Privzeta vrednost | Pomen                                   |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 B          | Začetno okno                            |
| `min_cwnd`           | 2 400 B           | Spodnja meja okna                       |
| `max_cwnd`           | 64 MiB            | Zgornja meja okna                       |
| `pacing_gain_ppm`    | 1 000 000         | Pacing ojačanje, v enoti delov milijona |
| `burst_byte_max`     | 64 KiB            | Zgornja meja posameznega izbruha        |
| `target_queue_delay` | 10 ms             | Ciljna zakasnitev v vrsti za `Smooth`   |

V načinu `Fiksno` `pacing_gain_ppm` predstavlja fiksno pacing hitrost v B/s, ne ojačanje. `sanitized()` omeji okno in ciljno zakasnitev na smiselno območje.

### Kodiranje/dekodiranje in numerična orodja

`CongestionConfig`, `CongestionMode`, `CongestionState` in `CongestionSnapshot` implementirajo `Encode` in `Decode` iz [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` se kodira kot mikrosekunde `u64`, način in stanje kot `u8`; nedoločene vrednosti enumov vrnejo napako. `SendDecision` in `HighspeedTuning` se uporabljata le lokalno, ne vstopata v žični format.

Modul `num` ponuja `mul_div`, `mul_div_ppm`, `mul_div_ns` in `byte_per_sec` ter z 64-bitno aritmetiko s fiksno vejico preprečuje programsko 128-bitno deljenje; modul `time` ponuja `micro`; `MinMax` je filter O(1) za ekstremne vrednosti v drsečem oknu. Kadar želite samostojno oceniti pasovno širino dostave, lahko neposredno uporabite `DeliveryRateEstimator` z `RateSample` in `PktRateState`.

## Podrobnosti ocenjevanja zmogljivosti

${ ./bench/detail.md }
