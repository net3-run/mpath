# Smachd chiongnais ioma-shlighe

Tha smachd chiongnais ri fhaighinn airson gach slighe lojisgeach — gun I/O, gun sònraichidh, gun nì trait: gheibh i samplaichean de dhearbhadh, call-phacaid is ùine-às, agus bidh i a' toirt a-mach uinneag, pacing is ro-ràdh cur. Thèid ùine a chur a-steach leis an neach-gairm mar `Instant`; chan eil an smachadair a' tòiseachadh ùineadair.

Tha eisimpleir eòlachd aig gach slighe sa cheangal aig a' charaid. Tha ceithir algairim air an sònrachadh gu seasmhach le `match`, agus faodar an sgaradh air an àithil — gheibh uinneag, RTT, bytes ann an sruth is staid pacing air adhart.

## Coimeas feabhas

${ ./bench/overview.md }

## Cleachdadh is eadar-aghaidh

```rust
//! Dèich gu bheil e a' sealltainn samplaichean dearbhadh is call-phacaid, a' gabhail ro-ràdh cur is a' sgarradh modh smachd chiongnais air an àithil.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Tha an t-ìre trasport a' cìs aon samplachd dearbhadh slighe
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Tha an seòladaire a' faighneachd an urrainn cur an-dràsta is uachdar sprìg aon-bhaidse
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Sgarradh modh air an àithil rè a' cur air adhart, a' glèidheadh uinneag, RTT, bytes ann an sruth is staid pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Tha tachartas call-phacaid a' lùghdachadh uinneag Balanced
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Nuair a thèid sgarradh a-rithist, gheibh an uinneag air a lùghdachadh air adhart, seach tòiseachadh mall ùr
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Cruthachadh is sgarradh

Chruthaich `Congestion::new(mode, cfg, now)` smachadair airson modh sònraichte; cleachdas `with_default(cfg, now)` `Highspeed`; shonaich `new_with_tuning` paramadairean an einsein luath-mhòr a bharrachd; asgarras `from_core` bho `CoreState` a bha ann mu thràth.

Tha `switch_mode(mode, now)` a' cur algairim eile an àite air an àithil is a' tilleadh `SwitchEvent`, a nì am modh a bha ann, am modh ùr, is `cwnd`、`ssthresh`、`srtt`、`min_rtt`、`inflight`、`pacing_rate` a chaidh a ghleidheadh a-nis.

Tha `mode`、`cfg`、`tuning` / `set_tuning`、`core_ref` / `into_core` air an cleachdadh airson staid a-staigh a lorg no a ghluasad.

### Tachartasan a-steach

Tha na raointean aig `AckSample`: `now`、`pkt_num`、`acked_byte`、`rtt`、`ack_delay`、`delivered` is `delivered_time`; thèid `ack_delay` a tharraing às an dàil cùis. Cuiridh `on_ack` aon dhearbhadh a-steach; ghabhar le `on_ack_with` / `on_ack_rate` samplachd luais a bharrachd.

Tha `persistent` aig `LossSample` a' ciallachadh nach deach cùrsa ath-thagradh a chàradh fhathast. Cuiridh `on_loss` call-phacaid a-steach; le `on_loss_detail(sample, repeat_loss)` thathar a' cleachdadh `repeat_loss` airson call-pacaid ath-chuir a chomharrachadh (LADR); chan eil call-phacaid ath-aithris rè ùine fuarachaidh ath-thagradh a' lùghdachadh na h-uinneig a-rithist.

Tha `on_timeout(now)` a' glanadh bytes ann an sruth, a' lughdachadh na h-uinneig gu an t-suidheachan as ìsle is a' tòiseachadh sgrùdadh a-rithist. Nì `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` làimhseachadh comharraichean ciongnais ECN, is thugaidh `refund_spurious_loss(byte)` air ais call-phacaid a chaidh a mhilleachadh.

### Clàradh cur is faighne

Tha `on_sent(byte)` a' clàradh an àireamh bytes a chaidh a thoirt don chard-nas; `on_sent_at(byte, now)` a' clàradh ùine a' chuir aig an aon àm, airson àireamhachadh pacing; `on_overhead_at` a' clàradh an àireamh cur le còst cheann.

Thilleas `decision(now)` `SendDecision`:

- `can_send`: a bheil bytes ann an sruth nas lugha na an uinneag.
- `pacing_delay`: an t-ùine a dh'fheumas tu a dh'fàgail oirbh gus am fosgail an t-uinneag ùine pacing ath.
- `cwnd`、`inflight`: an uinneag is bytes ann an sruth an-dràsta.
- `burst_byte_max`: uachdar aon sprìg, ghabhar `min(uachar rèiteachaidh, cwnd)`; ri `Smooth` thathar ga lughdachadh gu 8 KiB. Feumaidh an t-ghairmiche fhathast an luach as lugha a ghabhail eadar MTU na slighe is còmhla cùis cur.

Thilleas `pto()` tuairce ùine-às ath-chuir, aon dhiog na tha samplachd ann; thilleas `pacing_wait_for(byte, now)` an ùine a dh'fheumar a dh'fàgail oirbh airson àireamh sònraichte de bytes a chur.

Thilleas `snapshot()` `CongestionSnapshot`, a nì `mode`、`cwnd`、`ssthresh`、`srtt`、`min_rtt`、`inflight`、`pacing_rate`、`queue_delay`、`loss_ppm` is `state` a-nis. Bheir `cwnd`、`ssthresh`、`srtt`、`min_rtt`、`inflight`、`pacing_rate`、`state`、`loss_ppm` cothrom luath.

### Modaichean

| Modh        | Dòigh                                                                                               | Cleachdadh                                       |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Tuairc bandwidth is RTT as lugha, cuairteachadh ProbeBw is sgrùdadh lùghdachaidh uinneag ProbeRtt   | Faidhlichean mòra, cùl-shàrachadh                |
| `Smooth`    | Dàil cùis a chur faisg air an targaide, ùrachadh cùrsa RTT gu cunbhalach                            | Ùrachadh cùil, bideò, geamannan                  |
| `Balanced`  | Tòiseachadh mall, fàs ciùb, ceannairt call-phacaid RFC 9438 (beta = 0.7) is fuarachadh ath-thagradh | Àbhaist coitcheann                               |
| `Fixed`     | Uinneag stèidhichte is luais pacing stèidhichte                                                     | Ceanglaichean cuingichte, deuchainnean cinnteach |

Le `Highspeed`, thathar a' cothlamadh bandwidth lìbhris, gràidheant dàil cùis is leathad call-phacaid gus pacing a dh'atharrachadh. Nuair a tha dàil cùis fo 10 ms is a' sìneadh, thathar a' làimhseachadh mar call-pacaid air thuaiream: chan eil an uinneag ag atharrachadh, thathar a' dèanamh cothromachadh pacing gu `bandwidth / (1 - ìre call-pacaid)`, uachdar +25%, is lìbhreachas call-fìor le ath-chur taghte. Nuair a chaidh bàrr token ISP a bhrath gu a bhith a' gearradh, thathar a' sealpadh an luais as ùire, is nuair a chaidh an t-sruth a leigeil ma sgìth, thathar a' sgrùdadh le `2x → 4x → 8x` le ìrean.

Airson `Smooth`, is e `rtt - min_rtt - ack_delay` an dàil cùis; nuair nach eil seachad an t-uachdar is nach eil call-pacaid a' fàs miona, thathar a' leum air an lùghdachadh dhan àiche; ùraichidh RTT loidhne-bhùis às deidh uinneag 60 dhiogan. Is e 8 KiB uachdar aon sprìg stèidhichte.

Le `Fixed`, thathar a' seachnadh buaidh dearbhadh is call-pacaid air an uinneag, agus dìreach stadan a h-ùrachadh; bidh eisimpleir ùr a' cleachdadh luais stèidhichte san rèiteachadh, is nuair a thèid sgarradh a-steach rè a' cur air adhart, bidh luais pacing an-dràsta a' leanadh.

### Rèiteachadh

| Raon                 | Luach àbhaisteach | Ciall                                |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 bytes      | Uinneag tòiseachaidh                 |
| `min_cwnd`           | 2 400 bytes       | Suidheachan uinneag                  |
| `max_cwnd`           | 64 MiB            | Uachdar uinneag                      |
| `pacing_gain_ppm`    | 1 000 000         | Buannachd pacing, ann an miong-bhidh |
| `burst_byte_max`     | 64 KiB            | Uachdar aon sprìg                    |
| `target_queue_delay` | 10 ms             | Dàil cùis targaid airson `Smooth`    |

Ann am modh `Fixed`, tha `pacing_gain_ppm` a' ciallachadh luais pacing stèidhichte, ann an bytes gach diogan, seach buannachd. Gluaisidh `sanitized()` an uinneag is dàil targaid gu raon reusnach.

### Codach, dhiscodach is innealan-àireimh

Tha `CongestionConfig`、`CongestionMode`、`CongestionState` is `CongestionSnapshot` a' cur an gnìomh `Encode` is `Decode` bho [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). Codaidhear `Duration` mar `u64` micr-dhio, is codaidhear modaichean is stadan mar `u8`; thilleas earrab airson luachan enum air nach eil air an mìneachadh. Chan eil `SendDecision` is `HighspeedTuning` air an cleachdadh ach gu h-ionadail, chan eil iad a' dol a-steach don fhòram-lìn.

Tha am modal `num` a' solarachadh `mul_div`、`mul_div_ppm`、`mul_div_ns`、`byte_per_sec`，a' cleachdadh àireamhachd puing-stèidhichte 64-bit gus roinneadh 128-bit le bathar-bog a sheachnadh；tha am modal `time` a' solarachadh `micro`；'s e criathrag luachan iomallach O(1) le uinneag shleamhnach a th' ann an `MinMax`。Nuair a dh'fheumas tu leud-bann lìbhrigidh a mheasadh leat fhèin, faodaidh tu `DeliveryRateEstimator` agus `RateSample`, `PktRateState` a chleachdadh gu dìreach.

## Mion-fhiosrachadh luachadh feabhas

${ ./bench/detail.md }
