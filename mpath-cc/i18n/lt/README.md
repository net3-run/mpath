# Kelių maršrutų perkrovų valdymas

Kiekvienam loginiam maršrutui teikiamas perkrovų valdymas be I/O, atminties paskirstymo ir trait objektų: įvestis – patvirtinimų, paketų praradimo ir skirtųjų laiko imtys, išvestis – langas, pacing ir siuntimo sprendimai. Laiką kvietėjas perduoda kaip `Instant`; valdiklis nepaleidžia laikmačių.

Kiekvienas to paties ryšio maršrutas turi atskirą egzempliorių. Keturi algoritmai statiškai išrenkami per `match`; veikimo metu juos galima perjungti vietoje, paveldint lango, RTT, kelyje esančių baitų ir pacing būseną.

## Našumo palyginimas

${ ./bench/overview.md }

## Naudojimas ir sąsajos

```rust
//! Parodoma, kaip pateikti patvirtinimo ir paketo praradimo imtis, apdoroti siuntimo sprendimus ir vietoje perjungti perkrovos valdymo režimą.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Transporto sluoksnis praneša apie vieną maršruto patvirtinimo imtį
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Planuoklė užklausia, ar šiuo metu galima siųsti, ir kokia didžiausia vienos partijos protrūkio riba
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Veikimo metu vietoje perjungiamas režimas, išsaugant langą, RTT, kelyje esančius baitus ir pacing būseną
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Įvykus paketo praradimui, Balanced langas sumažinamas
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Pakartotinai perjungus paveldimas sumažintas langas, o ne iš naujo pradedamas lėtas startas
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Kūrimas ir perjungimas

`Congestion::new(mode, cfg, now)` sukuria nurodyto režimo valdiklį, `with_default(cfg, now)` naudoja `Highspeed`, `new_with_tuning` papildomai nurodo didelės spartos modulio parametrus, o `from_core` atkuria valdiklį iš esamos `CoreState`.

`switch_mode(mode, now)` vietoje pakeičia algoritmą ir grąžina `SwitchEvent` su senuoju ir naujuoju režimais bei paveldėtomis `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` reikšmėmis.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` skirti vidinei būsenai gauti arba perkelti.

### Įvykių įvestis

`AckSample` laukai apima `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` ir `delivered_time`; `ack_delay` atimamas iš eilės delsos. `on_ack` pateikia vieną patvirtinimą, o `on_ack_with` / `on_ack_rate` gali pridėti papildomą spartos imtį.

`LossSample` laukas `persistent` reiškia, kad praradimas išlieka po vieno atkūrimo rato. `on_loss` praneša apie paketo praradimą, o `on_loss_detail(sample, repeat_loss)` naudoja `repeat_loss` pakartotinai siunčiamo paketo praradimui pažymėti (LADR); pakartotiniai praradimai per atkūrimo pauzę antrą kartu lango nemažina.

`on_timeout(now)` išvalo kelyje esančius baitus, sumažina langą iki apatinės ribos ir iš naujo pradeda zondavimą. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` apdoroja ECN perkrovos žymas, o `refund_spurious_loss(byte)` kompensuoja klaidingai nustatytą praradimą.

### Siuntimo registravimas ir užklausos

`on_sent(byte)` registruoja tinklo plokštei perduotų baitų skaičių; `on_sent_at(byte, now)` taip pat įrašo siuntimo momentą pacing skaičiavimams; `on_overhead_at` registruoja siuntimo apimtį, įskaitant antraščių pridėtines išlaidas.

`decision(now)` grąžina `SendDecision`:

- `can_send`: ar kelyje esančių baitų skaičius mažesnis už langą.
- `pacing_delay`: kiek dar reikia laukti iki kito pacing laiko lango atsidarymo.
- `cwnd`, `inflight`: dabartinis langas ir kelyje esantys baitai.
- `burst_byte_max`: vieno protrūkio viršutinė riba, lygi `min(konfigūracijos riba, cwnd)`; `Smooth` ją dar sumažina iki 8 KiB. Kvietėjas vis tiek turi pasirinkti mažiausią reikšmę, atsižvelgdamas į maršruto MTU ir laisvą siuntimo eilės talpą.

`pto()` grąžina pakartotinio siuntimo skirtųjų laiko įvertį, o neturint imčių – vieną sekundę; `pacing_wait_for(byte, now)` grąžina laiką, kurio reikia palaukti norint išsiųsti nurodytą baitų skaičių.

`snapshot()` grąžina `CongestionSnapshot`, kuriame yra `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` ir `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` suteikia sparčiąją prieigą prie šių reikšmių.

### Režimai

| Režimas     | Principas                                                                                                      | Paskirtis                                      |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Įvertina pralaidumą ir mažiausią RTT, rotuoja pagal ProbeBw ir atlieka ProbeRtt zondavimą sumažindamas langą   | Dideli failai, atsarginės kopijos              |
| `Smooth`    | Eilės delsą artina prie tikslinės reikšmės, periodiškai atnaujina bazinį RTT                                   | Foniniai atnaujinimai, vaizdo įrašai, žaidimai |
| `Balanced`  | Lėtas startas, kubinis augimas, lango mažinimas praradus paketus pagal RFC 9438 (beta = 0.7) ir atkūrimo pauzė | Numatytasis universalusis režimas              |
| `Fixed`     | Fiksuotas langas ir fiksuota pacing sparta                                                                     | Riboti kanalai, deterministiniai testai        |

`Highspeed` pacing reguliuoja pagal pristatymo pralaidumą, eilės delsos gradientą ir praradimų nuolydį. Kai eilės delsa mažesnė nei 10 ms ir nedidėja, praradimai laikomi atsitiktiniais: langas nekeičiamas, pacing sparta kompensuojama iki `pralaidumas / (1 - praradimo dažnis)`, bet ne daugiau kaip +25 %, o tikrieji praradimai kompensuojami selektyviuoju pakartotiniu siuntimu. Nustačius, kad ISP žetonų kubilas apribojo srautą, užfiksuojama išmatuota sparta; panaikinus spartos apribojimą, zondavimas atliekamas `2x → 4x → 8x` laipteliais.

`Smooth` eilės delsa yra `rtt - min_rtt - ack_delay`; jei ji neviršija ribos, o praradimai neblogėja, lango dalijimas perpus praleidžiamas. Bazinis RTT atnaujinamas po 60 sekundžių lango. Vieno protrūkio viršutinė riba fiksuota – 8 KiB.

`Fixed` nepaiso patvirtinimų ir praradimų poveikio langui, atnaujina tik statistiką; naujas egzempliorius naudoja konfigūracijoje nurodytą fiksuotą spartą, o perjungus veikimo metu išlieka dabartinė pacing sparta.

### Konfigūracija

| Laukas               | Numatytoji reikšmė | Reikšmė                                   |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 baitų       | Pradinis langas                           |
| `min_cwnd`           | 2 400 baitų        | Apatinė lango riba                        |
| `max_cwnd`           | 64 MiB             | Viršutinė lango riba                      |
| `pacing_gain_ppm`    | 1 000 000          | Pacing stiprinimas, milijoninėmis dalimis |
| `burst_byte_max`     | 64 KiB             | Vieno protrūkio viršutinė riba            |
| `target_queue_delay` | 10 ms              | `Smooth` tikslinė eilės delsa             |

`Fixed` režimu `pacing_gain_ppm` reiškia fiksuotą pacing spartą baitais per sekundę, o ne stiprinimą. `sanitized()` pakoreguoja langą ir tikslinę delsą taip, kad jie tilptų į pagrįstas ribas.

### Kodavimas, dekodavimas ir skaitiniai įrankiai

`CongestionConfig`, `CongestionMode`, `CongestionState` ir `CongestionSnapshot` įgyvendina [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) `Encode` ir `Decode`. `Duration` koduojamas kaip mikrosekundžių `u64`, o režimas ir būsena – kaip `u8`; neapibrėžtos enumeracijos reikšmės grąžina klaidą. `SendDecision` ir `HighspeedTuning` naudojami tik vietoje ir neįeina į perdavimo formatą.

`num` modulis teikia `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, naudodamas 64 bitų fiksuotojo kablelio aritmetiką, kad būtų išvengta programinės įrangos 128 bitų dalybos; `time` modulis teikia `micro`; `MinMax` yra O(1) slenkančiojo lango ekstremumų filtras. Kai reikia savarankiškai įvertinti pristatymo pralaidumą, galima tiesiogiai naudoti `DeliveryRateEstimator` kartu su `RateSample` ir `PktRateState`.

## Išsamūs našumo vertinimo duomenys

${ ./bench/detail.md }
