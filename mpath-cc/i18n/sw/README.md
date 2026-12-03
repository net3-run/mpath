# Udhibiti wa Mshikilizi wa Njia Nyingi

Inaipa kila njia ya mantiki udhibiti wa mshikilizi bila I/O, bila usambazaji, bila vitu vya trait: kuingiza sampuli za uthibitisho, upotevu na muda wa kupungua, na kutoa dirisha, pacing na amri ya kutuma. Muda unatolewa na mtaamia kupitia `Instant`; mtendaji huanzishwi timer.

Njia nyingi za muunganiko mmoja zina kesi zao zisizogusanyika. Algoriti nne hutumia `match` ya mtoanisho tuli, na wakati wa uendeshaji zinaweza kubadilishwa mahali huku kurithisha dirisha, RTT, baeti zilizoko na hali ya pacing.

## Ulinganisho wa Ufanisi

${ ./bench/overview.md }

## Matumizi na Kifaa cha Kuingia

```rust
//! Onyesha jinsi ya kumaliza sampuli za uthibitisho na upotevu, kutumia amri ya kutuma na kubadilisha hali ya udhibiti wa mshikilizi mahali.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // Tabaka la usafirishaji linataja sampuli moja ya uthibitisho wa njia
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // Mtaala anauliza kama inawezekana kutuma sasa na kikomo cha mvurugo wa kundi kimoja
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Wakati wa uendeshaji, badilisha hali mahali, uhifadhi dirisha, RTT, baeti zilizoko na hali ya pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // Tukio la upotevu la data linasababisha dirisha la kupungua
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // Kubadilisha tena kurithisha dirisha lililopunguzwa, badala ya mwanzo polepole upya
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### Uundaji na Kubadilisha

`Congestion::new(mode, cfg, now)` inatengeneza mtendaji wa hali maalum, `with_default(cfg, now)` hutumia `Highspeed`, `new_with_tuning` inaongeza utaratibu wa injini ya kasi, `from_core` inarudisha kutoka kwa `CoreState` iliyopo.

`switch_mode(mode, now)` hubadilisha algoriti mahali na kurudisha `SwitchEvent`, ambapo ina hali ya zamani, hali mpya na zinazorithishwa `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` hutumiwa kuhoja au kusogeza hali ya ndani.

### Kuingiza Matukio

Sehemu za `AckSample` zinajumuisha `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` na `delivered_time`; `ack_delay` inachukuliwa kutoka kwa ufifiaji wa kiwiko. `on_ack` humaliza uthibitisho mmoja, `on_ack_with` / `on_ack_rate` zinaweza kuongeza sampuli za kasi za ziada.

`persistent` ya `LossSample` inaonyesha kwamba mzunguko mmoja wa upatikanaji bado haushindani. `on_loss` humaliza upotevu, `on_loss_detail(sample, repeat_loss)` hutumia `repeat_loss` kufafanua mtafsiri wa data kutoka upotevu tena (LADR); upotevu wa kizidishi wakati wa kupumzika cha upatikanaji hupunguza dirisha mara nyingi.

`on_timeout(now)` inaondoa baeti zilizoko, dirisha linapunguzwa hadi kiwango cha chini na kutafutishwa upya. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` inasimamia alama za mshikilizi za ECN, `refund_spurious_loss(byte)` inarudisha upotevu ambao ilitajwa kwa makosa.

### Usajili na Uhoja wa Utumizi

`on_sent(byte)` insajili idadi ya baeti zilizopitiwa kwa kadi ya mtandao; `on_sent_at(byte, now)` inarekodi wakati wa kutuma pamoja, kwa ajili ya kuhesabu pacing; `on_overhead_at` insajili kiasi cha kutuma chaki na gharama ya kichwa.

`decision(now)` inarudisha `SendDecision`:

- `can_send`: baeti zilizoko zinatoa dirisha.
- `pacing_delay`: muda gani zaidi unaosubiri hadi dirisha la wakati la pacing lifunguliwe tena.
- `cwnd`, `inflight`: dirisha la sasa na baeti zilizoko.
- `burst_byte_max`: kikomo cha mvurugo mmoja, kinachochukuliwa kama `min(kikomo cha usanifu, cwnd)`; `Smooth` inakanda zaidi hadi 8 KiB. Mtaamia bado anahitaji kuchukua kiwango cha chini kwa kulinganisha na MTU ya njia na ulinzi wa kiwiko cha kutuma.

`pto()` inarudisha makadirio ya muda wa kupungua wa mtafsiri, kimsingi ni sekunde moja kwa kupungua sampuli; `pacing_wait_for(byte, now)` inarudisha muda wa kusubiri wa kutuma idadi maalum ya baeti.

`snapshot()` inarudisha `CongestionSnapshot`, lenye `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` na `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` zinatoa ufikiaji wa haraka.

### Hali

| Hali        | Dhana                                                                                                         | Matumizi                               |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | Kukatambua mchanganyiko na RTT ndogo zaidi, mzunguko wa ProbeBw na utafutaji wa kupunguza dirisha wa ProbeRtt | Faili kubwa, nakili                    |
| `Smooth`    | Kufikisha ufifiaji wa kiwiko hadi thamani ya lengo, kusanifu RTT ya msingi kwa muda                           | Usasishaji wa nyuma, video, michezo    |
| `Balanced`  | Mwanzo polepole, ukuaji wa cube, kutoka kwa upotevu wa RFC 9438 (beta = 0.7) na kupumzika cha upatikanaji     | Chaguo-msingi, jumla                   |
| `Fixed`     | Dirisha thabiti na kasi ya pacing thabiti                                                                     | Mstari wa kikomo, uchunguzi wa uhakika |

`Highspeed` inatumia mchanganyiko wa kutoa, mwinjilaji wa ufifiaji wa kiwiko na mwinjilaji wa upotevu kusasisha pacing. Ufifiaji wa kiwiko chini ya 10 ms na hauongezwi unatumiwa kama upotevu wa nasibu: dirisha halibadiliki, pacing inatibiwa hadi `mchanganyiko / (1 - kiwango cha upotevu)`, kikomo cha juu +25%, upotevu wa kweli unajaa na mtafsiri wa kichaguo. Ikitambuliwa mzinga wa kila wa ISP unakata, kasi iliyopimwa inafungiwa, na kifoifisha kasi kikwotishwe unatafutishwa kwa hatua `2x → 4x → 8x`.

Ufifiaji wa kiwiko la `Smooth` ni `rtt - min_rtt - ack_delay`; kama haijapita kikomo na upotevu hauna kuwa mbaya, kupunguza kwa nusu kunatolewa; RTT ya msingi inasasishwa baada ya dirisha la sekunde 60. Kikomo cha mvurugo mmoja ni 8 KiB thabiti.

`Fixed` inadhania athari ya uthibitisho na upotevu kwenye dirisha, inarekodi takwimu tu; kesi mpya hutumia kasi thabiti kutoka kwa usanifu, na kubadilishwa wakati wa uendeshaji inafuata kasi ya pacing ya sasa.

### Usanifu

| Sehemu               | Thamani ya chaguo-msingi | Maana                                                   |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 baeti             | Dirisha la awali                                        |
| `min_cwnd`           | 2 400 baeti              | Kiwango cha chini cha dirisha                           |
| `max_cwnd`           | 64 MiB                   | Kikomo cha dirisha                                      |
| `pacing_gain_ppm`    | 1 000 000                | ongezeko la pacing, katika kiasi cha moja kwa mamilioni |
| `burst_byte_max`     | 64 KiB                   | Kikomo cha mvurugo mmoja                                |
| `target_queue_delay` | 10 ms                    | Lengo la ufifiaji wa kiwiko la `Smooth`                 |

Katika hali ya `Fixed`, `pacing_gain_ppm` inamaanisha kasi thabiti ya pacing, kipimo ni baeti kwa sekunde, siwa ongezeko. `sanitized()` inakandaa dirisha na uhabehabe wa lengo katika mpaka unaofaa.

### Ukodi na Kutoa-Kodi na Zana za Namba

`CongestionConfig`, `CongestionMode`, `CongestionState` na `CongestionSnapshot` zinafanya [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) `Encode` na `Decode`. `Duration` inakodiwa kama mikrosekunde `u64`, hali na hali zinaandikishwa kama `u8`; thamani ya enum isiyofafanuliwa inarudisha hitilafu. `SendDecision` na `HighspeedTuning` hutumiwa mahali tu, hazijaa muundo wa mstari.

Moduli ya `num` hutoa `mul_div`, `mul_div_ppm`, `mul_div_ns` na `byte_per_sec`, na hutumia arithmetiki ya nukta thabiti ya biti 64 kuepuka mgawanyo wa biti 128 unaofanywa na programu; moduli ya `time` hutoa `micro`; `MinMax` ni kichujio cha O(1) cha thamani za juu na za chini kwa dirisha linaloteleza. Unapohitaji kukadiria upana wa mkanda wa utoaji mwenyewe, unaweza kutumia moja kwa moja `DeliveryRateEstimator` pamoja na `RateSample` na `PktRateState`.

## Maelezo ya Tathmini ya Ufanisi

${ ./bench/detail.md }
