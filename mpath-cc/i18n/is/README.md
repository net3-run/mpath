# Fjölleiðarúmsstýring

Veitir rúmsstýringu án I/O, án minniskenns og án eiginleikaskjala fyrir hverja gagnleið. Inntaksdæmi: staðfestingar, pakkatap og tímaröð dæmi; úttaksdæmi: rúm, pacing og sendiákvörðun. Tími er sendur inn af kalli sem `Instant`, stýrirninn setur ekki á tímaáætlun.

Margar leiðir sama tengisins, hver heldur sjálfstæðu dæmi. Fjórar aðferðir eru stilltar fast með `match`; hægt er að skipta um aðferð í keyrslunni á staðbundinn og taka við rúmi, RTT, bytum í ferli og pacing ástandi.

## Samningur á afköstum

${ ./bench/overview.md }

## Notkun og tengistapi

```rust
//! Sýnir hvernig staðfestingar og pakkatapsdæmi eru send, sendiákvörðun er notuð og rúmsstýringshamur er skiptur um á staðbundinn.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Gagnflutningshlutinn sendir eina leiðarstaðfestingu
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Skipullinn spyr hvort hægt sé að senda og hámarksstörð sprekkusendingar í einu loti
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Skipta um ham í keyrslunni á staðbundinn, vista rúm, RTT, bytur í ferli og pacing ástand
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Pakkatapatími lægir rúmið í Balanced ham
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Þegar skipt er um ham aftur er rúmið tekin við eftir minnkun, ekki endurnýjuð hæg startun
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Myndun og skipting

`Congestion::new(mode, cfg, now)` myndar stýrilyfti í tilteknum hami, `with_default(cfg, now)` notar `Highspeed`, `new_with_tuning` tilgreinir viðbætur stjórntölur hraðraðans, `from_core` endurheimtir úr tilvist `CoreState`.

`switch_mode(mode, now)` skiptir út um aðferð á staðbundinn og skilar `SwitchEvent` sem inniheldur gamlan ham, nýjan ham og erfðuð gildi: `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` eru notuð til að spyrja eða flytja innri ástand.

### Atburðainntak

Reiknilínur `AckSample` eru `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` og `delivered_time`; `ack_delay` er dregið úr röðinni biðtíma. `on_ack` sendir eina staðfestingu, `on_ack_with` / `on_ack_rate` geta fylgt viðbótum hraðadæmi.

`persistent` í `LossSample` bendir á að endurheimtloti hafi ekki hreinsað. `on_loss` sendir pakkatap, `on_loss_detail(sample, repeat_loss)` merkir endursendingu pakka sem tapaðist aftur (LADR) með `repeat_loss`; endurteknar pakkatakistur í kælingartíma endurheimtar eyða rúmi ekki aftur.

`on_timeout(now)` hreinsar bytur í ferli, rúmið fellur neðst mörk og endurleit er gerð. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` meðhöndlar ECN rúmmerki, `refund_spurious_loss(byte)` gefur til baka rökrétt pakkatap.

### Skráning og skýrsla sendinga

`on_sent(byte)` skráir bytufjölda sem sendir til netkorts; `on_sent_at(byte, now)` skráir einnig senditíma, til pacing reiknings; `on_overhead_at` skráir sendingarmagn með hausálagi.

`decision(now)` skilar `SendDecision`:

- `can_send`: hvort bytur í ferli séu færri en rúmið.
- `pacing_delay`: hversu lengi þarf að biðast þar til næsti pacing gluggi opnast.
- `cwnd`, `inflight`: núverandi rúm og bytur í ferli.
- `burst_byte_max`: hámarksstærð sprekkusendingar í einu loti, tekin sem `min(stillingarmörk, cwnd)`; `Smooth` tightar frekar niður í 8 KiB. Kallarinn þarf samt að mæla við MTU leiðar og leigjudýr sendiröðar og velja minnsta gildið.

`pto()` skilar endursendingartímamarka skalan, eina sekúndu ef engin dæmi eru; `pacing_wait_for(byte, now)` skilar bíðutíma til að senda tiltekna fjölda byta.

`snapshot()` skilar `CongestionSnapshot` með `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` og `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` veita hraðaðgang.

### Hamir

| Hamur       | Hugmynd                                                                                           | Notkun                               |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Áskorar bandbreidd og lágmark RTT, snýr í ProbeBw lotum og gerir ProbeRtt rúmlægingu              | Stórir skrár, öryggisafrit           |
| `Smooth`    | Nælur röðinni biðtíma að markgildi, endurnýjar grunnlínu RTT á reglulegum bilum                   | Bakgrunnsendingar, myndskeið, leikir |
| `Balanced`  | Hæg startun, þriðju veldis vöxtur, RFC 9438 pakkatakistulæging (beta = 0.7) og endurheimtarkæling | Sjálfgefinn almennhamur              |
| `Fixed`     | Fast rúm og fastur pacing hraði                                                                   | Takmarkað tengi, ákvörðunarreið      |

`Highspeed` stillir pacing út frá afhentri bandbreidd, röðinni biðtíma halla og pakkatakistuhlutfalli. Ef röðinni biðtími er undir 10 ms og eykur ekki, er talað um tilviljunartapakatapakistur: rúmið hreyfist ekki, pacing er háð `bandbreidd / (1 - pakkataparáttur)` með 25% hámarki, raunverulegt tap er bætt með valvins endursendingu. Þegar auðkennt er að ISP leikstjörpukassi hafi skorðað, er mæltur hraði lokaður; þegar skorður er felld er leiðgengra með `2x → 4x → 8x` þrepum.

Röðinni biðtími `Smooth` er `rtt - min_rtt - ack_delay`; ef markgildi er ekki yfir og pakkatap er ekki verra er tvöföldun skipt yfir; grunnlínu RTT er endurnýjað eftir 60 sekúndna glugga. Hámarksstærð sprekkusendingar er fast 8 KiB.

`Fixed` sýnir fram á staðfestingar og pakkatap varðandi rúmið, uppfærir aðeini tölfræði; nýtt dæmi notar fasta hraða úr stillingum, við innherg í keyrslunni er núverandi pacing hraði notaður áfram.

### Stillingar

| Reiknilína           | Sjálfgefnar gildi | Þýðing                                    |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 byr        | Rótarrúm                                  |
| `min_cwnd`           | 2 400 byr         | Lágmarksrúm                               |
| `max_cwnd`           | 64 MiB            | Hámarksrúm                                |
| `pacing_gain_ppm`    | 1 000 000         | Pacing auki, í einingum af miljunum       |
| `burst_byte_max`     | 64 KiB            | Hámarksstærð sprekkusendingar í einu loti |
| `target_queue_delay` | 10 ms             | Markgildi röðinni biðtíma í `Smooth`      |

Í `Fixed` ham merkir `pacing_gain_ppm` fasta pacing hraða, í bytum í sekúndu, en ekki aukinn. `sanitized()` þjöppar rúm og markgildi biðtíma innan við sanngærn mörk.

### Code- og afturkóðun og tölutól

`CongestionConfig`, `CongestionMode`, `CongestionState` og `CongestionSnapshot` útfæra `Encode` og `Decode` úr [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` er kóðað sem ósekúndur `u64`, hamur og ástand kóðað sem `u8`; ótilgreindar gildi skila villu. `SendDecision` og `HighspeedTuning` eru aðeini notað á staðbundins, fara ekki í línusnið.

`num` einingin býður upp á `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, sem notar 64-bita fastapunktaútreikning til að forðast 128-bita deilingu í hugbúnaði; `time` einingin býður upp á `micro`; `MinMax` er O(1) runniglugga-öfgagildissía. Þegar áætla þarf afhendingarbandvídd sjálfur er hægt að nota `DeliveryRateEstimator` ásamt `RateSample`, `PktRateState`.

## Nánari upplýsingar um afköstamælingar

${ ./bench/detail.md }
