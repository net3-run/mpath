# बहु-पथ अवरोधन नियन्त्रण

प्रत्येक तार्किक पथका लागि I/O-रहित, आवंटन-रहित, र trait-वस्तु-रहित अवरोधन नियन्त्रण प्रदान गर्छ: इनपुटमा पुष्टि, प्याकेट ह्रास र समय-सीमा नमूना, आउटपुटमा विंडो, पेसिङ र पठाउने निर्णय। समय कल्यानकर्ताद्वारा `Instant` मा पास गरिन्छ, नियन्त्रकले टाइमर सुरु गर्दैन।

एउटै कनेक्सनका धेरै पथहरूले स्वतन्त्र उदाहरणहरू राख्छन्। चारवटा विधिहरू `match` सटिक डिस्प्याच प्रयोग गर्छन्, चलाउँदा स्थानमै रूपान्तरण गरी विंडो, RTT, गतिमान बाइट र पेसिङ अवस्था वंशगति गर्न सकिन्छ।

## प्रदर्शन तुलना

${ ./bench/overview.md }

## प्रयोग र अन्तर्मुख

```rust
//! पुष्टि र प्याकेट ह्रास नमूना पेश गर्नु, पठाउने निर्णय उपभोग गर्नु र अवरोधन नियन्त्रण मोड स्थानमै रूपान्तरण गर्ने प्रदर्शन।

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // ट्रांसफर तहले एउटा पथ पुष्टि नमूना रिपोर्ट गर्छ
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // शेड्युलरले हाल पठाउन सकिन्छ कि छुट्याउने र एउटा ब्याच बर्स्टको अधिकतम
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // चलाउँदा स्थानमै मोड रूपान्तरण, विंडो, RTT, गतिमान बाइट र पेसिङ अवस्था संरक्षित
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // प्याकेट ह्रास घटनाले Balanced विंडोलाई पछाडि तान्छ
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // पुनः रूपान्तरण गर्दा सिकोडिएको विंडो वंशगति गर्छ, नयाँ ढिलो-सुरु गर्दैन
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### निर्माण र रूपान्तरण

`Congestion::new(mode, cfg, now)` ले निर्दिष्ट मोडको नियन्त्रक सिर्जना गर्छ, `with_default(cfg, now)` ले `Highspeed` प्रयोग गर्छ, `new_with_tuning` ले उच्च-गति इन्जिन मापदण्ड थपेर निर्दिष्ट गर्छ, `from_core` ले पुरानो `CoreState` बाट पुनर्स्थापना गर्छ।

`switch_mode(mode, now)` ले विधि स्थानमै प्रतिस्थापन गर्छ र `SwitchEvent` फर्काउँछ, जसमा पुरानो मोड, नयाँ मोड र वंशगत `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` समावेश छ।

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` ले आन्तरिक अवस्था छूट्ने वा सार्वपर्य गर्न प्रयोग हुन्छ।

### घटना इनपुट

`AckSample` का फिल्डहरूमा `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` र `delivered_time` समावेश छन्; `ack_delay` लाई कतुली विलम्बबाट घटाइन्छ। `on_ack` ले एउटा पुष्टि पेश गर्छ, `on_ack_with` / `on_ack_rate` ले थप दर नमूना संलग्न गर्न सक्छ।

`LossSample` को `persistent` ले पुनर्स्थापना चक्र अझै समाधान नभएको जनाउँछ। `on_loss` ले प्याकेट ह्रास पेश गर्छ, `on_loss_detail(sample, repeat_loss)` ले `repeat_loss` मार्फत पुनः-पठाइएको प्याकेट फेरि हराएको (LADR) चिह्नित गर्छ; पुनर्स्थापना शीतकाल अवधिभित्रको दोहोरो ह्रास विंडोलाई दोहोरिएर घटाउँदैन।

`on_timeout(now)` ले गतिमान बाइट खाली गर्छ, विंडो न्यूनतममा झर्छ र फेरि खोज गर्छ। `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` ले ECN अवरोधन चिन्ह प्रसङ्ग गर्छ, `refund_spurious_loss(byte)` ले गलत-चिह्नित ह्रास फिर्ता गर्छ।

### पठाउने दर्ता र छूट्ने

`on_sent(byte)` ले नेटकार्डसँग दिएका बाइटहरू दर्ता गर्छ; `on_sent_at(byte, now)` ले पठाउने समय पनि रेकर्ड गर्छ, पेसिङ गणनाका लागि; `on_overhead_at` ले हेडर ओभरहेडसहितको पठाउने मात्रा दर्ता गर्छ।

`decision(now)` ले `SendDecision` फर्काउँछ:

- `can_send`: गतिमान बाइट विंडो भन्दा कम छ कि छैन।
- `pacing_delay`: अर्को पेसिङ समय-सञ्झ्याल खुल्न अझ कति पर्छ।
- `cwnd`, `inflight`: हालको विंडो र गतिमान बाइट।
- `burst_byte_max`: एउटा बर्स्टको अधिकतम, `min(विन्यास-मापदण्ड, cwnd)` लिइन्छ; `Smooth` ले 8 KiB सम्म अझ कडा बनाउँछ। कल्यानकर्ताले पथ MTU र पठाउने कतुली शेषसँग न्यूनतम लिनुपर्छ।

`pto()` ले पुनः-पठाइ समय-सीमा अनुमान फर्काउँछ, नमूना नभएमा एक सेकेन्ड; `pacing_wait_for(byte, now)` ले निर्दिष्ट बाइट पठाउन पर्ने प्रतिक्षा समय फर्काउँछ।

`snapshot()` ले `CongestionSnapshot` फर्काउँछ, जसमा `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` र `state` समावेश छन्। `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` का लागि छिटो पहुँच उपलब्ध छ।

### मोड

| मोड         | विचार                                                                                | प्रयोग                           |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | ब्यान्डविथ र न्यूनतम RTT अनुमान, ProbeBw रोटेशन र ProbeRtt विंडो-घटाउने खोजी         | ठूलो फाइल, बैकअप                 |
| `Smooth`    | कतुली विलम्बले लक्ष्य मानसम्म नजिक्याउन, चक्रिय रूपमा आधार RTT नवोन्मोजन             | पृष्ठभूमि अद्यावधिक, भिडियो, खेल |
| `Balanced`  | ढिलो सुरु, त्रिघातीय वृद्धि, RFC 9438 ह्रास-पछाडि (beta = 0.7) र पुनर्स्थापना शीतकाल | डिफाल्ट सामान्य                  |
| `Fixed`     | स्थिर विंडो र स्थिर पेसिङ दर                                                         | सीमित लिंक, निश्चित परीक्षण      |

`Highspeed` ले बन्दावजाँ दर, कतुली विलम्ब प्रवणता र ह्रास ढालबाट पेसिङ समायोजन गर्छ। कतुली विलम्ब 10 ms भन्दा कम र वृद्धि नभएमा यादृच्छिक ह्रास मानिन्छ: विंडो अचल, पेसिङ `ब्यान्डविथ / (1 - ह्रास-दर)` सम्म सन्तुलन गर्छ, अधिकतम +25%, वास्तविक ह्रास चयनात्मक पुनः-पठाइले पूरक गर्छ। ISP टोकन-बकेट कटाई पहिचान गर्दा मापदण्ड दर लक गर्छ, वेग-सीमा हटाउँदा `2x → 4x → 8x` सीढी खोजी गर्छ।

`Smooth` को कतुली विलम्ब `rtt - min_rtt - ack_delay` हुन्छ, अवमान नभए र ह्रास बिस्तार नभएमा अर्धार्ध नगर्छ; आधार RTT 60 सेकेन्ड सञ्झ्यालपछि नवोन्मोजन हुन्छ। एउटा बर्स्टको अधिकतम 8 KiB स्थिर छ।

`Fixed` ले पुष्टि र ह्रासको विंडोमा असर बेवास्ता गर्छ, केवल सांख्यिकी अद्यावधिक गर्छ; नयाँ उदाहरण विन्यासमा स्थिर दर प्रयोग गर्छ, चलाउँदा भित्रिएमा हालको पेसिङ दर जारी राख्छ।

### विन्यास

| फिल्ड                | डिफाल्ट मान | अर्थ                            |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 बाइट | प्रारम्भिक विंडो                |
| `min_cwnd`           | 2 400 बाइट  | विंडो न्यूनतम                   |
| `max_cwnd`           | 64 MiB      | विंडो अधिकतम                    |
| `pacing_gain_ppm`    | 1 000 000   | पेसिङ लाभ, दश-लाखान्नको इकाईमा  |
| `burst_byte_max`     | 64 KiB      | एउटा बर्स्टको अधिकतम            |
| `target_queue_delay` | 10 ms       | `Smooth` को लक्ष्य कतुली विलम्ब |

`Fixed` मोडमा `pacing_gain_ppm` ले स्थिर पेसिङ दर जनाउँछ, इकाई बाइट प्रति सेकेन्ड, लाभ होइन। `sanitized()` ले विंडो र लक्ष्य विलम्बलाई उपयुक्त दायरातर्फ क्ल्याम्प गर्छ।

### कोड र एन्कोड र संख्यात्मक उपकरण

`CongestionConfig`, `CongestionMode`, `CongestionState` र `CongestionSnapshot` ले [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) को `Encode` र `Decode` कार्यान्वयन गर्छन्। `Duration` लाई माइक्रोसेकेन्ड `u64` मा एन्कोड गरिन्छ, मोड र अवस्था `u8` मा; परिभाषित नभएका एनम मानहरू त्रुटि फर्काउँछन्। `SendDecision` र `HighspeedTuning` केवल स्थानीय प्रयोगका लागि हुन्, रेखा-फर्मातमा प्रवेश गर्दैनन्।

`num` मोड्युलले `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec` प्रदान गर्छ, 64-बिट फिक्स्ड-पोइन्ट गणना प्रयोग गरी सफ्टवेयर 128-बिट भागबण्डाबाट बच्न; `time` मोड्युलले `micro` प्रदान गर्छ; `MinMax` O(1) स्लाइडिङ विन्डो चरम-मान फिल्टर हो। डेलिभरी ब्यान्डविथ आफैं अनुमान गर्नुपर्दा, `DeliveryRateEstimator` र `RateSample`, `PktRateState` सिधै प्रयोग गर्न सकिन्छ।

## प्रदर्शन मूल्याङ्कन विवरण

${ ./bench/detail.md }
