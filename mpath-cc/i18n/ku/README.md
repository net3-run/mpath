# Kontrola Kongestiyonê ya Pir-Rê

Ji bo her rêya mantîkî, kontrola kongestiyonê ya bê I/O, bê belavkirin û bê objektên trait peyda dike: nûnerên piştrastkirin, windabûna pakeyan û derbasbûna demê wekî nûner werdigire, pencere, pacing û biryarên şandinê wekî derxistinî dide. Dem ji alî dawîker ve wekî `Instant` tê xebatandin, kontroler timeran destnve nake.

Gelek rêyên heman girêdanê her yek wekî mînakên serbixwe li hêlê ne. Çar algorîtm bi `match` ve wekî belavkirina statîk têne bikaranîn, di dema koçeyê de li cihê xwe diguherin û pencere, RTT, byteyên li ser rê û rewşa pacing mîras digirin.

## Berawirdkirina Performansê

${ ./bench/overview.md }

## Bikaranîn û Rûber

```rust
//! Nimûneya peyda kirina nûnerên piştrastkirin û windabûna pakeyan, bikaranîna biryarên şandinê û guhertina moda kontrola kongestiyonê li cihê xwe.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Reşenga veguhestînê nûnera piştrastkirina rêyekê raporkir
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Navekî piştrast dike ka niha şandinê mimkun e an na û sînokeke herî zêde ya burtê yek-anî
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Di koçeyê de moda li cihê xwe diguherîne, pencere, RTT, byteyên li ser rê û rewşa pacing dihêlin
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Bûyeke windabûna pakeyan pencera Balanced dikişîne
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Dema din guhertinê pencereya kêm-bûyî mîras digire, ne destpêka hêdî ya nû
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Avakirin û Guhertin

`Congestion::new(mode, cfg, now)` kontrolera moda diyar-kirî çêdike, `with_default(cfg, now)` `Highspeed` bikar tîne, `new_with_tuning` parameterên motorê bilez zêde dike, `from_core` ji `CoreState` ya heyî ve vedigere.

`switch_mode(mode, now)` algorîtmê li cihê xwe diguherîne û `SwitchEvent` vedigerîne, ku moda kevnar, moda nû û `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` ya mîras-diyar tê de ye.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` ji bo pirsîn an veguhestina rewşa navxweyî têne bikaranîn.

### Daxwînên Bûyeran

Qadên `AckSample` tê de `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` û `delivered_time` hene; `ack_delay` ji derbasbûna rêzikînê ve tê derxistin. `on_ack` piştrastkirineke yekcarê pêşkêş dike, `on_ack_with` / `on_ack_rate` dikarin nûnerên leza zêde bi xwe bibin.

`persistent` ya `LossSample` nîşan dide ku careke vegerandinê hîn nehatî tamîn. `on_loss` windabûna pakeyan pêşkêş dike, `on_loss_detail(sample, repeat_loss)` bi `repeat_loss` pakeya dubare-bandûr a carevî windabûyî (LADR) nîşan dide; windabûna dubare di dema sarbûna vegerandinê de pencereyê carevî kêm nake.

`on_timeout(now)` byteyên li ser rê vala dike, pencere dadike sînokeke jêrîn û care din lêgerînê pêk tîne. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` nîşanên kongestiyonê ECN bi rê ve dibe, `refund_spurious_loss(byte)` windabûna xelet-qebûjkirî vedigerîne.

### Qeydkirin û Pirsandina Şandinê

`on_sent(byte)` hejmara byteyan ku ji bo karta torê hatine dayîn qeyd dike; `on_sent_at(byte, now)` di heman demê de dema şandinê tomar dike, ji bo hesabkirina pacing; `on_overhead_at` qewareya şandinê ya bi berxwedana sernavê re qeyd dike.

`decision(now)` `SendDecision` vedigerîne:

- `can_send`: ka byteyên li ser rê ji pencereyê kêmtir in an na.
- `pacing_delay`: çend dem heta ku pencera dema paşîn a pacing bive.
- `cwnd`, `inflight`: pencereya niha û byteyên li ser rê.
- `burst_byte_max`: sînokeke herî zêde ya burtê yekcarî, `min(sînokeke sêwirandinê, cwnd)` girtî ye; `Smooth` wê zêdetir bi 8 KiB zengîn dike. Dawîker hîn jî divê bi MTU ya rê û qalderiya rêza şandinê ya kêmtirîn bigire.

`pto()` texmîna derbasbûna demê ya dubare-bandûrî vedigerîne, bê nûner wekî yek çirke; `pacing_wait_for(byte, now)` dema ku ji bo şandina hejmara diyar-kirî ya byteyan hewce ye vedigerîne.

`snapshot()` `CongestionSnapshot` vedigerîne, ku `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` û `state` tê de ye. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` aksesê bilez peyda dikin.

### Moda

| Moda        | Nêrîna bingehîn                                                                                     | Bikaranîn                             |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Leza torê û RTT ya herî kêm texmîn dike, bi ProbeBw ve zivirî û bi ProbeRtt ve pencere kêm-digihîne | Pelên mezin, berdan                   |
| `Smooth`    | Bi dergasbûna rêzikînê nêzîkî nirxa armanc dike, RTT ya bingehîn bi awayekî periyodîk nûjen dike    | Nûjenkirina paşxanê, vîdyo, lîstik    |
| `Balanced`  | Destpêka hêdî, mezinbûna sê-kare, windabûna pakeyan RFC 9438 (beta = 0.7) û sarbûna vegerandinê     | Bingehîn û giştî                      |
| `Fixed`     | Pencereya sabît û leza pacing a sabît                                                               | Girêdana sînorkirî, ceriyana diyarker |

`Highspeed` leza torê ya dagirtî, gradyana dergasbûna rêzikînê û şûnava windabûna pakeyan bikar tîne ji bo rûkeftina pacing. Dema dergasbûna rêzikînê ji 10 ms kêmtir e û nabe zêde, wekî windabûna bêserûberî tê hesibandin: pencere naguhere, pacing bi `leza torê / (1 - rêjeya windabûnê)` ve tê berhev kirin, sînor +25%, windabûna rastîn bi dubare-bandûra bijartî tê tamîn. Piştî naskirina qutkirina token-bucket a ISP, leza pîvandî tê qulinkirin, dema sînorkirinê tê rakirin, bi rêzeyên `2x → 4x → 8x` tê lêgerîn.

Dergasbûna rêzikînê ya `Smooth` wekî `rtt - min_rtt - ack_delay` tê hesibandin, dema sînor nehatiye qutkirin û windabûna pakeyan xerab nabe, nîvekîkirin tê derbas kirin; RTT ya bingehîn piştî pencereya 60 çirkeyî nûjen dike. Sînokeke herî zêde ya burtê yekcarî wekî 8 KiB sabît e.

`Fixed` bandora piştrastkirin û windabûna pakeyan li ser pencereyê paşguh dike, tenê istatîstîk nûjen dike; mînaka nû leza sabît a di sêwirandinê de bikar tîne, dema di koçeyê de tê gihandin, leza pacing a niha domandî ye.

### Sêwirandin

| Qad                  | Nirxa bingehîn | Wate                                             |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 byte    | Pencereya destpêkê                               |
| `min_cwnd`           | 2 400 byte     | Sînokeke jêrîn a pencereyê                       |
| `max_cwnd`           | 64 MiB         | Sînokeke jorîn a pencereyê                       |
| `pacing_gain_ppm`    | 1 000 000      | Zêdekirina pacing, yek ji milyonan wekî yekîneye |
| `burst_byte_max`     | 64 KiB         | Sînokeke herî zêde ya burtê yekcarî              |
| `target_queue_delay` | 10 ms          | Derbasbûna rêzikînê ya armanc a `Smooth`         |

Di moda `Fixed` de `pacing_gain_ppm` leza pacing a sabît nîşan dide, yekîneyê byte li ser çirkeyê ye, ne zêdekirin. `sanitized()` pencere û derbasbûna armancê di navqadeya guncav de digire.

### Kodkirin û Dekodkirin û Amûjên Hejmarî

`CongestionConfig`, `CongestionMode`, `CongestionState` û `CongestionSnapshot` `Encode` û `Decode` ya [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) temam dikin. `Duration` wekî mîkroçirke `u64` tê kodkirin, moda û rewş wekî `u8` têne kodkirin; nirxên enumên ne-pênasandî hatê xeletiyê vedigerîne. `SendDecision` û `HighspeedTuning` tenê di cih de têne bikaranîn, nabin beşê formatê xetê.

Modûla `num` fonksiyonên `mul_div`, `mul_div_ppm`, `mul_div_ns` û `byte_per_sec` peyda dike; bi hesabên 64-bit ên xalê sabît ji dabeşkirina 128-bit a nermalavê dûr dikeve; modûla `time` fonksiyona `micro` peyda dike; `MinMax` fîlterekî xalên sînorî yê pencereya herikînê ya O(1) e. Dema ku hewce be ku bandê paşdehê bi xwe texmîn bikî, dikare rasterast `DeliveryRateEstimator` û `RateSample`, `PktRateState` bikar bîne.

## Detayên Nirxandina Performansê

${ ./bench/detail.md }
