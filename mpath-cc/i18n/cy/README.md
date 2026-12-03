# Rheolyd Cenhedlliaeth Aml-lwybr

Rheolyd cenhedlliaeth heb I/O, heb ad-dynnu, heb obyectau trait ar gyfer pob lwybr rhyngweithiol: rhoddir samplau cadarnhau, collwedd a chyd-ddi fel mewnbwn, a ffenestr, cyfraddu a phenderfyniad anfon fel allbwn. Rhoddir amser gan y galwfydd fel `Instant`, nid yw'r rheolydd yn cychwyn timester.

Mae pob lwybr o fewn yr un cysylltiad yn cadw uned annibynnol. Defnyddir `match` i ddosbarthu'n statig rhwng pedwar algorythm; gellir newid modd yn lleol yn ystod rhedeg gan ddal y ffenestr, RTT, bytedd ar y daith a sefyllfa cyfraddu fel trosglwyddiad.

## Cymhariaeth Perfformiad

${ ./bench/overview.md }

## Defnydd a Rhyngwyneb

```rust
//! Dyma: cyflwyno samplau cadarnhau a chollwedd, defnyddio penderfyniadau anfon a newid modd rheolyd cenhedlliaeth yn lleol.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Rhyhaddega'r haen gwlith un sampl cadarnhau lwybr
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Gofyn i'r gweithlydd a yw'n bosib anfon ar hyn ac uchafswm gwthladd un bach
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Newid modd yn lleol yn ystod rhedeg, gweddi y ffenestr, RTT, bytedd ar y daith a sefyllfa cyfraddu
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Digwyddiad collwedd sy'n gwthio ffenestr Balanced i lawr
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Ar ail-newid, mae'r ffenestr wedi'i lleihau yn cael ei throsglwyddo, nid ail-gychwyn araf
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Adeiladu a Newid Modd

Mae `Congestion::new(mode, cfg, now)` yn creu rheolydd mewn modd penodedig; `with_default(cfg, now)` yn defnyddio `Highspeed`; `new_with_tuning` yn newid paramedrau injan gyflym ychwanegol; `from_core` yn adfer o `CoreState` presennol.

Mae `switch_mode(mode, now)` yn amnewid yr algorythm yn lleol ac yn dychwelyd `SwitchEvent` sy'n cynnwys y modd hynaf, y modd newydd a'r `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` a drosglwyddwyd.

Defnyddir `mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` i ymchwilio neu ddirwyn sefyllfa fewnol.

### Mewnbwn Digwyddiadau

Mae meysydd `AckSample` yn cynnwys `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` a `delivered_time`; tynnir `ack_delay` o oedi taweliad. Cyflwyno un cadarnhau gyda `on_ack`; gall `on_ack_with` / `on_ack_rate` gynnwys sampl cyfradd ychwanegol.

Mae `persistent` mewn `LossSample` yn dangos nad yw un cylch adfer eto wedi'i gywiro. Cyflwyno collwedd gyda `on_loss`; mae `on_loss_detail(sample, repeat_loss)` yn defnyddio `repeat_loss` i nodi bod pwac ail-anzoni wedi colli (LADR); nid yw collwedd droil o fewn oedi adfer yn lleihau'r ffenestr eto.

Purio bytedd ar y daith, gwerthu'r ffenestr i'r isafswm aildyfynu aildyfynu gyda `on_timeout(now)`. Delio â chynnwys cenhedlliaeth ECN gyda `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)`; adfer collwedd gamgrynoledig gyda `refund_spurious_loss(byte)`.

### Cofrestru Anfon a Chwilio

Cofrestru nifer y bytedd a roddwyd i'r cartref rhwyd gyda `on_sent(byte)`; cofnodi amser anfon yn ogystal gyda `on_sent_at(byte, now)` ar gyfer cyfraddu; cofrestru anfon gydag effaith pen gyda `on_overhead_at`.

Dychwelyd `SendDecision` gan `decision(now)`:

- `can_send`: a yw bytedd ar y daith yn llai na'r ffenestr.
- `pacing_delay`: faint o amser parhau o dan nesaf tŵs cyfraddu.
- `cwnd`, `inflight`: ffenestr a bytedd ar y daith presennol.
- `burst_byte_max`: uchafswm gwthladd un tro, cymharu `min(uchafswm gosod, cwnd)`; mae `Smooth` yn rhwydo i 8 KiB. Mae'r galwfydd yn dal yn rhaid cymhariaethu â MTU'r lwybr a digonoldeb cwis anfon.

Dychwelyd amcangyfrif amser-estyn ail-anzoni gan `pto()`, un eiliad pan nad o samplau; dychwelyd amser aros ar gyfer anfon nifer penodedig o bytedd gan `pacing_wait_for(byte, now)`.

Dychwelyd `CongestionSnapshot` gan `snapshot()`, gan gynnwys `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` a `state`. Mae `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` ar gael fel trysana cychwynnol.

### Moddau

| Modd        | Dull                                                                                      | Defnydd                          |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Amcangyfrif lled degos a RTT isaf, cylchdroi ProbeBw a phrofiad ProbeRtt lleihau ffenestr | Ffeiliau mawr, warchodd          |
| `Smooth`    | Oedi taweliad yn agosáu at werth targed, newid RTT sylfaen yn gylchredol                  | Diweddariad cefn, ffilm, gemau   |
| `Balanced`  | Cychwyn araf, twfros ciwbïcg, gwanhau collwedd RFC 9438 (beta = 0.7) a oedi adfer         | Modd gwrandew                    |
| `Fixed`     | Ffenestr sefydlog a chyfradd cyfraddu sefydlog                                            | Dolen gyfyngedig, prawf sefydlog |

Mae `Highspeed` yn cyfuno lled degos cyflwyno, graddiad oedi taweliad a graddiad collwedd i gyfraddu. Pan fo oedi taweliad yn is na 10 ms ac heb dyndod, trinia fel collwedd ar hap: ffenestr heb newid, cyfraddu yn cywiro i `lled degos / (1 - cyfradd collwedd)`, uchaf +25%, gwir golli gan ail-anzoni ddewis. Ar adnabod tralio tocen-tydd ISP, lacio cyfradd mesur; pan goll gwyro, profi'n graddfa `2x → 4x → 8x`.

Mae oedi taweliad `Smooth` yn `rtt - min_rtt - ack_delay`, osgoi hanner pan nad yw'n gwerthfawr a collwedd yn well; newid RTT sylfaen ar ôl ffenestr 60 eiliad. Uchafswm gwthladd un tro sefydlog 8 KiB.

Mae `Fixed` yn anwybyddu effaith cadarnhau a chollwedd ar y ffenestr, newid ystadegau yn unig; defnyddio cyfradd sefydlog o'r gosodiad ar uned newydd, dal y cyfradd cyfraddu presennol pan mewn modd yn ystod rhedeg.

### Gosodiad

| Maes                 | Gwerth rhagosodedig | Ystyr                               |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 byted        | Ffenestr gynnar                     |
| `min_cwnd`           | 2 400 byted         | Isafswm ffenestr                    |
| `max_cwnd`           | 64 MiB              | Uchafswm ffenestr                   |
| `pacing_gain_ppm`    | 1 000 000           | Gwedd cyfraddu, uned yn un cant mil |
| `burst_byte_max`     | 64 KiB              | Uchafswm gwthladd un tro            |
| `target_queue_delay` | 10 ms               | Oedi taweliad targed `Smooth`       |

Yn modd `Fixed`, mae `pacing_gain_ppm` yn golygu cyfradd cyfraddu sefydlog mewn byted yr eiliad, nid gwedd. Mae `sanitized()` yn rhoi ffenestr a oedi targed yn ystod rhesymol.

### Codio a Decodio a Offer Rhifiadol

Mae `CongestionConfig`, `CongestionMode`, `CongestionState` a `CongestionSnapshot` yn gweithredu `Encode` a `Decode` [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). Codir `Duration` fel `u64` microeiliad; codir moddau a sefyllta fel `u8`; mae gwerthoedd enum heb eu diffinio'n dychwelyd gwall. Defnyddir `SendDecision` a `HighspeedTuning` yn lleol yn unig, nid mewn fformat llinell.

Mae'r modiwl `num` yn darparu `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, gan ddefnyddio rhifyddeg pwynt sefydlog 64-bit i osgoi rhannu 128-bit mewn meddalwedd; mae'r modiwl `time` yn darparu `micro`; mae `MinMax` yn hidlydd eithafion ffenestr llithro O(1). Pan fydd angen i chi amcangyfrif y lled band cyflwyno eich hun, gallwch ddefnyddio `DeliveryRateEstimator` a `RateSample`, `PktRateState` yn uniongyrchol.

## Manylebau Asesu Perfformiad

${ ./bench/detail.md }
