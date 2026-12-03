# ማብራት-መንገድ መግረዝ ቁጥብ

እያንዳንዱ ሎጂካዊ መንገድ ያለ I/O፣ ያለ ማስገኛ፣ ያለ trait ነገር ያለው መግረዝ ቁጥብ ይቀራረቃል፦ ግቤቶቹ ግብኑ፣ ማጣት እና ጊዜ ማለፍ ምሳሌዎች ናቸው፣ ውጤቶቹ ማት፣ ፍጥነት ወሰን (pacing) እና የመላኪያ ውሳኔ ናቸው። ጊዜው ከሰጪው በ `Instant` ይላከዳል፤ ተቆጣጣሪው ጊዜ መቆጣጠሪያ አይጀምርም።

በአንድ ግጥመት ውስጥ ያሉ ማብራት መንገዶች እያንዳንዱ ንጽጽ፣ ገጣ-ገጣ ኩነት ይይዛሉ። ስድስት አልጎሪዝሞች `match` ለስታቲክ ስፍት ይጠቀሙ፤ በአሠራሪ ጊዜ ውስጥ በራሱ ቦታ ሊለወጡ ይችላሉ እና ማት፣ RTT፣ በጉዞ ላይ ያሉ ባይቶች እና ፍጥነት ወሰን (pacing) ኩነት ይወርሱ።

## የፍጥነት ማወዳደሪያ

${ ./bench/overview.md }

## ጥቅምና መገቢያ

```rust
//! ግብኑና ማጣት ምሳሌዎች መስጠት፣ የመላኪያ ውሳኔ መታጠፍ እና መግረዝ ቁጥብ ሞዴታ በራሱ ቦታ መለወጥ ማሳየት።

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // የተላኪ ደረጃ ለአንድ መንገድ ግብኑ ምሳሌ ይጨምራል
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // ማስተዋወቂያው በአሁኑ ሰዓት መላኪያ ሊሆን እንደሚችል እና አንድ ወቅታዊ ግፊያ ክፍል ወሰን ጠይቀኛል
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // በአሠራሪ ጊዜ ውስጥ በራሱ ቦታ ሞዴታ ለውጥ፣ ማት፣ RTT፣ በጉዞ ላይ ባይቶች እና ፍጥነት ወሰን (pacing) ኩነት ጭቆታ
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // ማጣት ማስተዋወቂያ Balanced ማትን ለማንሳት ያገባል
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // ሁለተኛ ሌሎ ዳግም ሲለወጥ የቀነሰውን ማት ይወርሳል፣ በአዲስ ቀስተኛ መጀመሪያ ሳይሆን
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### ግባቤና ሌውጥ

`Congestion::new(mode, cfg, now)` የተወሰነ ሞዴታ ንድፊያ ይፈጥራል፣ `with_default(cfg, now)` `Highspeed` ይጠቀማል፣ `new_with_tuning` የፍጥነት ሞተር መግቢያ ነጥቦችን ተጨማሪ ይወስናል፣ `from_core` ከተገኘው `CoreState` ይመለሳል።

`switch_mode(mode, now)` አልጎሪዝሙን በራሱ ቦታ ይቀይራል እና `SwitchEvent` ይመልሳል፣ ይህም ጥቅል ሞዴታ፣ አዲስ ሞዴታ እና ያለመከተል `cwnd`፣ `ssthresh`፣ `srtt`፣ `min_rtt`፣ `inflight`፣ `pacing_rate` ያቀድማል።

`mode`፣ `cfg`፣ `tuning` / `set_tuning`፣ `core_ref` / `into_core` ውስጣዊ ኩነት ለመጠየቅ ወይም ለመቀየር ያገለግላሉ።

### የዝግጅት ግቤት

`AckSample` መስፈርቶች `now`፣ `pkt_num`፣ `acked_byte`፣ `rtt`፣ `ack_delay`፣ `delivered` እና `delivered_time`ን ያካትታሉ፤ `ack_delay` ከማቆያ ግድብ ይቀነሳል። `on_ack` አንድ ጊዜ ግብኑ ይጨምራል፣ `on_ack_with` / `on_ack_rate` ተጨማሪ ፍጥነት ምሳሌ ሊያካትቱ ይችላሉ።

`LossSample` ግባብ `persistent` አንድ ማግኔት ዙጥ ባልተጠገበ መሆኑን ይገልጻል። `on_loss` ማጣት ይጨምራል፣ `on_loss_detail(sample, repeat_loss)` `repeat_loss` ሙላ-ለኬ ጥቅል እንደገና መጣት (LADR) ለማጥባቀር ያጠቀማል፤ በማግኔት ዝና ውስጥ ያለ እንደገና ማጣት ማትን እንደገና አይቀንስም።

`on_timeout(now)` በጉዞ ላይ ያሉ ባይቶችን ያጣግራል፣ ማት ወደ ከዳ ገደብ ይቀንሳል እና እንደገና ይመሰክራል። `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` ECN መግረዝ ማሳያ ያደራጃል፣ `refund_spurious_loss(byte)` ስህተት-ታይቷል ማጣትን ይመልሳል።

### የመላኪያ ምዝገባና ጠይቅ

`on_sent(byte)` ወደ አውታረ-ሽፋገር ካርድ የተላኩ ባይቶችን ይመዘግባል፤ `on_sent_at(byte, now)` የመላኪያን ጊዜም በአንድነት ይመዘግባል፣ ፍጥነት ወሰን (pacing) ስሌት ለመጠቀም፤ `on_overhead_at` ጭቡጥ-ማጣቀሚያ ጭጋገትን ይመዘግባል።

`decision(now)` `SendDecision` ይመልሳል፦

- `can_send`፦ በጉዞ ላይ ያሉ ባይቶች ከማት ያነሱ ናቸው።
- `pacing_delay`፦ ክፍተ-ጊዜ ፍጥነት ወሰን (pacing) ማቆያ እስኪከፋ ድረስ ስንት ጊዜ ማሳጠፍ ያስፈልጋል።
- `cwnd`፣ `inflight`፦ የአሁን ማት እና በጉዞ ላይ ያሉ ባይቶች።
- `burst_byte_max`፦ አንድ ወቅታዊ ግፊያ ክፍል ወሰን፣ `min(አቀማመጥ ወሰን, cwnd)` እንደሚወሰድ፤ `Smooth` ወደ 8 KiB ይጠባብቃል። ሰጪው ግን ከመንገድ MTU እና የመላኪያ ክፍል መፈለጊያ ጋር ለጥብ ትንሽ ወሰን መጠንጠር አለብት።

`pto()` የሙላ-ለኬ ጊዜ ማለፍ ውሳኔ ይመልሳል፣ ምሳሌ ሳይኖር አንድ ሰከንድ፤ `pacing_wait_for(byte, now)` የተወሰኑ ባይቶችን ለመላክ የሚያስፈልግ ጊዜ ይመልሳል።

`snapshot()` `CongestionSnapshot` ይመልሳል፣ `mode`፣ `cwnd`፣ `ssthresh`፣ `srtt`፣ `min_rtt`፣ `inflight`፣ `pacing_rate`፣ `queue_delay`፣ `loss_ppm` እና `state` ያካትታል። `cwnd`፣ `ssthresh`፣ `srtt`፣ `min_rtt`፣ `inflight`፣ `pacing_rate`፣ `state`፣ `loss_ppm` ወፍራጭ ግቢያ ይሰጣሉ።

### ሞዴታዎች

| ሞዴታ         | አመክንዛ                                                                 | ወግድ                    |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | ፍጥነትንና ንክጓት RTTን ይገምታል፣ በ ProbeBw ዙጥ እና ProbeRtt ማት ማንሳት ጠቅላፍ ያደርጋል   | ትላልቅ ፋይሎች፣ ንቁ-ጠቅላ      |
| `Smooth`    | በማቆያ ግድብ ወደ መግቢያ ዋጋ ርግጭት፣ በመደበኩ ግብ-መልስ ጊዜ ዳግም አወዳዳ                    | የኋላ-ታሪክ ማዘመን፣ ቪዲዮ፣ ጨዋታ |
| `Balanced`  | ቀስተኛ መጀመሪያ፣ ሶስት-ሳይንታዊ እድገት፣ RFC 9438 ማጣት ማንሳት (beta = 0.7) እና ማግኔት ዝና | ወጣ-ጀምሪያ ንክፈኛ           |
| `Fixed`     | ጠንቀቅ ማትና ጠንቀቅ ፍጥነት ወሰን (pacing) ፍጥነት                                  | ገደብ-ሰጊያ፣ ርጋጭ ሙከራ       |

`Highspeed` የተላኩ ፍጥነት፣ የማቆያ ግድብ ልዩነት እና የማጣት ተጓዳኝነት አጠቃላይ ፍጥነት ወሰን (pacing) ይሞከራል። ማቆያ ግድብ ከ 10 ms ያነሰ እና አይጨምርም ከሆነ በቅርፁ ማጣት ይቆጠራል፦ ማት አይንቀሳቀስም፣ ፍጥነት ወሰን `ፍጥነት / (1 - ማጣት ተጓዳኝነት)` ይደረስ፣ ወሰን +25%፣ ረጅም ማጣት በምላ-ግራ ተመራጭ ሙላ-ለኬ ይሞላል። ISP ጠቅላ-ትዕዛዝ ማቁረጥ ከተረጋገጠ የተለካውን ፍጥነት ይከተዋል፣ ገደብ ከተከፈተ በ `2x → 4x → 8x` ደረጃ ጠቅላፍ ይሞከራል።

`Smooth` የማቆያ ግድብ `rtt - min_rtt - ack_delay` ነው፣ ከላይ-ትገቢ አልባ እና ማጣት አልተበላጣም ከሆነ ቀለል-ሙላ ይቀራል፤ ግብ-መልስ ጊዜ ከ 60 ሰከንድ ክፍል በኋላ ዳግም ይአወዳል። አንድ ወቅታዊ ግፊያ ክፍል ወሰን ወደ 8 KiB ይጠጋል።

`Fixed` ግብኑና ማጣት ከማት ላይ ያለውን ተጽእኖ ይተዋል፣ ስታቲስቲክስን ብቻ ይዘምናል፤ አዲስ ኩነት ሲፈጠር በአቀማመጥ ውስጥ ያለውን ጠንቀቅ ፍጥነት ይጠቀማል፤ በአሠራሪ ጊዜ ሲገባ ግን የአሁኑን ፍጥነት ወሰን (pacing) ፍጥነት ይቀጥታል።

### አቀማመጥ

| መስፈርት                | መጀመሪያ ዋጋ    | ማብራሪያ                        |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 ባይቶች | መጀመሪያ ማት                     |
| `min_cwnd`           | 2 400 ባይቶች  | የማት ዝቅ-ገደብ                   |
| `max_cwnd`           | 64 MiB      | የማት ከፍ-ገደብ                   |
| `pacing_gain_ppm`    | 1 000 000   | የፍጥነት ወሰን ግባር፣ በሚሊዮን-ኪኮነት ጋር |
| `burst_byte_max`     | 64 KiB      | አንድ ወቅታዊ ግፊያ ክፍል ወሰን         |
| `target_queue_delay` | 10 ms       | የ `Smooth` ዋና-ማቆያ ግድብ        |

በ `Fixed` ሞዴታ `pacing_gain_ppm` ጠንቀቅ ፍጥነት ወሰን (pacing) ፍጥነትን ይገልጻል፣ ምርጫ ባይት በሰከንድ፣ ግባር ሳይሆን። `sanitized()` ማትና ዋና-ማቆያን ወደ ምቹ ክፍል ይገድባል።

### መቆጣጠሪያና ስሌታ መሣሪያዎች

`CongestionConfig`፣ `CongestionMode`፣ `CongestionState` እና `CongestionSnapshot` የ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) `Encode` እና `Decode` ያስፈጽማሉ። `Duration` ወደ ሚክሮ-ሰከንድ `u64` ይቆጠጥጋል፣ ሞዴታ እና ኩነት ወደ `u8`፤ ያልተቀመጡ ቁልፍ-ሙከራ ዋጋዎች ስህተት ይመልሳሉ። `SendDecision` እና `HighspeedTuning` በሶት-ቀደም ብቻ ይጠቀማሉ፣ ለመስመር-ፎርማት አይገቡም።

`num` ሞጁል `mul_div`፣ `mul_div_ppm`፣ `mul_div_ns`፣ `byte_per_sec` ያቀርባል፤ እነዚህም በ64-ቢት ቋሚ-ነጥብ ስሌት የሶፍትዌር 128-ቢት ክፍፍልን ያስወግዳሉ፤ `time` ሞጁል `micro` ያቀርባል፤ `MinMax` የO(1) ተንሸራታች መስኮት ጽንፈኛ-እሴት ማጣሪያ ነው። የማድረሻ ባንድዊድዝን በራስዎ መገመት ሲያስፈልግ፣ `DeliveryRateEstimator` እና `RateSample`፣ `PktRateState` በቀጥታ መጠቀም ይችላሉ።

## የፍጥነት ግምት ማሳያ

${ ./bench/detail.md }
