# Mitme tee lahingujuhtimine

Iga loogilise tee jaoks pakub lahingujuhtimist ilma I/O, paigalduseta ja trait-objektideta: sisendiks kinnitused, paketi kaotused ja ajaajamata näited, väljundiks aken, pacing ja saatmiskorraldus. Aega edastab helistaja `Instant`-ina, juhtimisseade ei käivita taimerit.

Sama ühenduse mitmed teed hoiavad igaüks oma eraldi instantsi. Neli algoritmi kasutavad `match`-i staatiliseks jaotamiseks; töös on võimalik kohapeal vahetada ja pärandada akna, RTT, lendmises olevate baidide ja pacing oleku.

## Jõudlusvertlus

${ ./bench/overview.md }

## Kasutamine ja liides

```rust
//! Näidis: kinnituse ja paketi kaotuse näitide esitamine, saatmiskorralduste tarbimine ja lahingujuhtimise režiimi kohapealne vahetamine.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Ülekandekiht edastab ühe tee kinnitusnäidi
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Ajastur pärib, kas praegu on võimalik saata, ja ühe eraldise maksimaalne suurus
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Töös vaheta režiimi kohapeal, säilitades akna, RTT, lendmises olevad baunid ja pacing oleku
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Paketi kaotuse sündmus põhjustab Balanced akna taandumise
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Järgmise vahetamisel pärandatakse vähenenud akent, mitte alustada aeglast käivitust uuesti
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Loomine ja vahetamine

`Congestion::new(mode, cfg, now)` loob määratud režiimi juhtimisseadme, `with_default(cfg, now)` kasutab `Highspeed`-i, `new_with_tuning` täiendab kiiruse mootori parameetreid, `from_core` taastab olemasolevast `CoreState`-ist.

`switch_mode(mode, now)` asendab algoritmi kohapeal ja tagastab `SwitchEvent`-i, mis sisaldab vana režiimi, uut režiimi ning pärandatud `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` on ette nähtud sisemise oleku pärimiseks või migreerimiseks.

### Sündmuste sisend

`AckSample` väljad hõlmavad `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` ja `delivered_time`; `ack_delay` lahjub järjekorra viivestusest. `on_ack` esitab ühekordse kinnituse, `on_ack_with` / `on_ack_rate` lisab täiendavaid kiiruse näiteid.

`LossSample` välj `persistent` tähendab, et üks taastusring on endiselt parandamata. `on_loss` esitab paketi kaotuse, `on_loss_detail(sample, repeat_loss)` märgistab uuesti saadetud paketi uuesti kaotuks (LADR) `repeat_loss`-iga; taastumise jahutusperioodi korduvad kaotused ei vähenda akna korduvvalt.

`on_timeout(now)` tühjendab lendmises olevad baunid, akna laskumine alumisele piirile ja uuesti sondimine. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` töötleb ECN lahingu märgistuse, `refund_spurious_loss(byte)` tagastab valesti tuvastatud paketi kaotuse.

### Saatmise registreerimine ja pärimine

`on_sent(byte)` registreerib võrgukaardile edastatud baidide arvu; `on_sent_at(byte, now)` salvestab samal ajal saatmise ajahetke pacing arvutamiseks; `on_overhead_at` registreerib pealkaega koormusega saatmiskoguse.

`decision(now)` tagastab `SendDecision`:

- `can_send`: kas lendmises olevad baunid on väiksemad kui aken.
- `pacing_delay`: kui kaua tuleb oodata, kuni järgmine pacing aken on avatud.
- `cwnd`, `inflight`: praegune aken ja lendmises olevad baunid.
- `burst_byte_max`: ühe eraldise maksimaalne suurus, võetakse `min(konfiguratsiooni piir, cwnd)`; `Smooth` kitsendab veel 8 KiB-ni. Helistaja peab võtma miinimumi tee MTU-st ja saatmisjärjekorra vabast mahust.

`pto()` tagastab uuesti saatmise ajaajami hindamise, näidita ühe sekundi; `pacing_wait_for(byte, now)` tagastab määratud baidide saatmiseks ooteaja.

`snapshot()` tagastab `CongestionSnapshot`-i, sisaldab `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` ja `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` pakuvad lühendatud ligipääsu.

### Režiimid

| Režiim      | Lähendus                                                                                             | Rakendus                                    |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Kanalaibi ja miinimum RTT hindamine, ProbeBw vaheldumisi ja ProbeRtt akna vähendamise sondimine      | Suured failid, varundamine                  |
| `Smooth`    | Järjekorra viivestuse ligipüüdmine sihtväärtusele, perioodiline baas-RTT uuendamine                  | Taustal uuendused, video, mängud            |
| `Balanced`  | Aeglane käivitamine, kuupkasv, RFC 9438 paketi kaotuse taandumine (beta = 0.7) ja taastumise jahutus | Vaikimisi üldine                            |
| `Fixed`     | Püsiv aken ja püsiv pacing kiirus                                                                    | Piiratud ühendused, deterministlikud testid |

`Highspeed` kohandab pacing-ku tarbitud kanalaibi, järjekorra viivestuse gradiendi ja kaotuste kaldega. Kui järjekorra viivetus on alla 10 ms ja ei kasva, käideldakse juhusliku kaotusena: aken püsib, pacing korrigeeritakse `kanalaibu / (1 - kaotustase)`-ni, miilium +25%, tegelikud kaotused täidetakse selektiivse uuesti saatmisega. ISP sildikasti lõikamine tuvastatuna lukustatakse mõõdetud kiirus, piiramise vabastamisel sonditakse `2x → 4x → 8x` astmenukaul.

`Smooth` järgi järjekorra viivetus on `rtt - min_rtt - ack_delay`; kui piiri ei ületata ja kaotused ei halvene, hüpatakse poolestamine; baas-RTT uuendatakse 60 sekundi akna järel. Ühe eraldise maksimaalne suurus on püsivalt 8 KiB.

`Fixed` eirab kinnituste ja kaotuste mõju aknale, uuendab ainult statistikat; uus instants kasutab konfiguratsioonis määratud püsivat kiirust, töös sisselülitamisel jätkatakse praegust pacing kiirust.

### Konfiguratsioon

| Väli                 | Vaikimisi väärtus | Tähendus                                    |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 baiti      | Algakna                                     |
| `min_cwnd`           | 2 400 baiti       | Akna alumine piir                           |
| `max_cwnd`           | 64 MiB            | Akna ülemine piir                           |
| `pacing_gain_ppm`    | 1 000 000         | Pacing kordaja, miljonehkanda ühikute kaupa |
| `burst_byte_max`     | 64 KiB            | Ühe eraldise maksimaalne suurus             |
| `target_queue_delay` | 10 ms             | `Smooth` sihtjärjekorra viivetus            |

`Fixed` režiimis `pacing_gain_ppm` tähendab püsivat pacing kiirust, ühikuid baidi sekundis, mitte kordajat. `sanitized()` piirdab akna ja sihtviivituse mõistlike piiride sisse.

### Koodimine/dekoodimine ja arvutilised abivahendid

`CongestionConfig`, `CongestionMode`, `CongestionState` ja `CongestionSnapshot` rakendavad [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) `Encode` ja `Decode`. `Duration` kodeeritakse mikrosekundina `u64`, režiimid ja olekud kodeeritakse `u8`-ina; määramata loetelu väärtused tagastavad viga. `SendDecision` ja `HighspeedTuning` kasutatakse ainult lokaalselt ega kuulu juhi vormingusse.

`num` moodul pakub `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, kasutades 64-bitist fikseeritud punktiga aritmeetikat, et vältida tarkvaralist 128-bitist jagamist; `time` moodul pakub `micro`; `MinMax` on O(1) libiseva akna ekstreemumfilter. Kui on vaja ise hinnata kohaletoimetamise ribalaiust, saab otse kasutada `DeliveryRateEstimator` ning `RateSample`, `PktRateState`.

## Jõudluse hindamise üksikasjad

${ ./bench/detail.md }
