# बहु-पथ संदत्तीनता नियंत्रण

प्रत्येक लॉजिकल पथ के लिए I/O-मुक्त, आवंटन-मुक्त, trait-वस्तु-मुक्त संदत्तीनता नियंत्रण: इनपुट रूप में एकरूपता, पैकेट-हानि और टाइमआउट नमूने; आउटपुट रूप में विंडो, pacing और प्रसारण निर्णय। समय कॉलर द्वारा `Instant` के रूप में पास किया जाता है, नियंत्रक कोई टाइमर प्रारम्भ नहीं करता।

एक ही कनेक्शन के कई पथ स्वतंत्र उदाहरण धारण करते हैं। चार एल्गोरिदम `match` से स्थिर वितरण के ज़रिए विभाजित होते हैं; चालू अवस्था में on-the-spot स्वैप संभव है और विंडो, RTT, in-flight बाइट व pacing स्थिति उत्तराधिकृत होती है।

## प्रदर्शन तुलना

${ ./bench/overview.md }

## उपयोग और इंटरफ़ेस

```rust
//! एकरूपता व पैकेट-हानि नमूने साभित कर प्रसारण निर्णय की उपभोग एवं संदत्तीनता-नियंत्रण मोड का on-the-spot स्वैप का प्रदर्शन।

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // ट्रांसपोर्ट लेवल एक पथ-एकरूपता नमूने की रिपोर्टिंग करता है
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // शेड्यूलर वर्तमान में प्रसारण की अनुमति और एक-बैच बर्स्ट सीमा का पूछता है
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // चालू अवस्था में on-the-spot मोड स्वैप, विंडो, RTT, in-flight बाइट व pacing स्थिति बरकरदार रखता है
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // पैकेट-हानि घटना से Balanced विंडो पीछे हटती है
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // पुनः स्वैप पर संकुचित विंडो उत्तराहित होती है, दोबारा slow-start नहीं होती
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### निर्माण और स्वैप

`Congestion::new(mode, cfg, now)` निर्दिष्ट मोड का नियंत्रक रचता है, `with_default(cfg, now)` `Highspeed` प्रयोग करता है, `new_with_tuning` अतिरिक्त हाई-स्पीड इंजन पैरामीटर निर्धारित करता है, `from_core` अभिन्न `CoreState` से पुनर्स्थापित करता है।

`switch_mode(mode, now)` on-the-spot एल्गोरिदम बदलता है और `SwitchEvent` वापस करता है, जिसमें पुराना मोड, नया मोड व उत्तराहित `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` सम्मिलित हैं।

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` आंतरिक स्थिति के पूछताछ या स्थानांतरण हेतु प्रयुक्त होते हैं।

### घटना इनपुट

`AckSample` के फ़ील्ड में `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` व `delivered_time` सम्मिलित हैं; `ack_delay` को कतार विलंब से घटाया जाता है। `on_ack` एक एकरूपता साभित करता है, `on_ack_with` / `on_ack_rate` अतिरिक्त दर नमूने के साथ प्रयोग हो सकते हैं।

`LossSample` का `persistent` दर्शाता है कि एक पुनर्स्थापना चक्र में अभी तक मरम्मत नहीं हुई है। `on_loss` पैकेट हानि साभित करता है, `on_loss_detail(sample, repeat_loss)` में `repeat_loss` पुनः-प्रसारित पैकेट की दोबारा हानि (LADR) की चिह्नित करता है; पुनर्स्थापना शीतल अवधि में पुनरावृत्त हानि विंडो का दोहरा घटाव नहीं करती।

`on_timeout(now)` in-flight बाइटों को खाली करता है, विंडो निचली सीमा तक ले आता है और पुनः अन्वेषण करता है। `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` ECN संदत्तीनता चिह्न का प्रबंधन करते हैं, `refund_spurious_loss(byte)` भ्रमित हानि वापस करता है।

### प्रसारण पंजीकरण व पूछताछ

`on_sent(byte)` NIC को सौंपे गए बाइटों का पंजीकरण करता है; `on_sent_at(byte, now)` साथ में प्रसारण समय दर्ज करता है, pacing गणना हेतु; `on_overhead_at` हेडर-शामिल overhead वाली प्रसारण मात्रा दर्ज करता है।

`decision(now)` `SendDecision` वापस करता है:

- `can_send`: in-flight बाइट विंडो से कम हैं या नहीं।
- `pacing_delay`: अगले pacing समय-विंडो खुलने तक कितनी प्रतीक्षा करनी होगी।
- `cwnd`, `inflight`: वर्तमान विंडो व in-flight बाइट।
- `burst_byte_max`: एकल बर्स्ट ऊपरी सीमा, `min(रचना सीमा, cwnd)` की तरह ली जाती है; `Smooth` में 8 KiB तक और सीमित। कॉलर को पथ MTU व प्रसारण कतार शेषता से भी न्यूनतम लेना होगा।

`pto()` पुनः-प्रसारण टाइमआउट अनुमान वापस करता है, नमूने अनुपस्थित पर एक सेकंड; `pacing_wait_for(byte, now)` निर्दिष्ट बाइट संख्या प्रसारित करने हेतु आवश्यक प्रतीक्षा समय वापस करता है।

`snapshot()` `CongestionSnapshot` वापस करता है, जिसमें `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` व `state` सम्मिलित हैं। `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` की त्वरित पहुँच उपलब्ध है।

### मोड

| मोड         | दृष्टिकोण                                                                         | प्रयोजन                       |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | बैंडविड्थ व न्यूनतम RTT का अंदाज़ा, ProbeBw घुमाव व ProbeRtt विंडो-संकोचन अन्वेषण | बड़ी फ़ाइल, बैकअप             |
| `Smooth`    | कतार विलंब को लक्ष्य मान तक समीपी बनाना, आवर्ती आधार RTT अपडेट                    | बैकग्राउंड अपडेट, वीडियो, गेम |
| `Balanced`  | slow-start, घन-वृद्धि, RFC 9438 हानि-संकोचन (beta = 0.7) व पुनर्स्थापना शीतल      | डिफ़ॉल्ट सामान्य              |
| `Fixed`     | स्थिर विंडो व स्थिर pacing दर                                                     | सीमित लिंक, निश्चितता परीक्षण |

`Highspeed` डिलीवरी बैंडविड्थ, कतार-विलंब ढलान व हानि ढलान के संयोजन से pacing समायोजित करता है। कतार विलंब 10 ms से कम व वृद्धि न होने पर संयोगात्मक हानि की तरह संचालित: विंडो स्थिर, pacing `बैंडविड्थ / (1 - हानि दर)` तक सत्यापन, अधिकतम +25%, वास्तविक हानि चयनात्मक पुनः-प्रसारण से पूर्ण। ISP टोकन-बाल्ट कटौती पहचानने पर मापित दर लॉक, रेट-लिमिट हटाने पर `2x → 4x → 8x` सीढ़ीवार अन्वेषण।

`Smooth` का कतार विलंब `rtt - min_rtt - ack_delay` होता है, सीमा-अतिक्रमण व हानि-बुदधित न होने पर आधे करने से विलंब; आधार RTT 60 सेकंड विंडो के बाद अपडेट। एकल बर्स्ट ऊपरी सीमा स्थिर 8 KiB।

`Fixed` एकरूपता व पैकेट हानि का विंडो पर असर नज़रअंदाज़ करता है, केवल सांख्यिकी अद्यतन; नवीन उदाहरण रचना में स्थिर दर प्रयोग करता है, चालू अवस्था में प्रवेश पर वर्तमान pacing दर जारी रखता है।

### रचना

| फ़ील्ड               | डिफ़ॉल्ट मान | अर्थ                          |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 बाइट  | प्रारंभिक विंडो               |
| `min_cwnd`           | 2 400 बाइट   | विंडो निचली सीमा              |
| `max_cwnd`           | 64 MiB       | विंडो ऊपरी सीमा               |
| `pacing_gain_ppm`    | 1 000 000    | pacing लाभ, दशमलाख-अंश में    |
| `burst_byte_max`     | 64 KiB       | एकल बर्स्ट ऊपरी सीमा          |
| `target_queue_delay` | 10 ms        | `Smooth` का लक्ष्य कतार विलंब |

`Fixed` मोड में `pacing_gain_ppm` स्थिर pacing दर का सार्वेक्षक, इकाई बाइट-प्रति-सेकंड, लाभ नहीं। `sanitized()` विंडो व लक्ष्य विलंब को उचित सीमाओं में समायोजित करता है।

### संयोजन-विभाजन व संख्यात्मक साधन

`CongestionConfig`, `CongestionMode`, `CongestionState` व `CongestionSnapshot` [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) का `Encode` व `Decode` लागू करते हैं। `Duration` माइक्रोसेकंड `u64` में संयोजित, मोड व स्थिति `u8` में संयोजित; अविनिश्चित एन्यूम मान त्रुटि वापस करते हैं। `SendDecision` व `HighspeedTuning` केवल स्थानीय उपयोग हेतु, रेख-प्रारूप में नहीं।

`num` मॉड्यूल `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec` प्रदान करता है, 64-बिट फिक्स्ड-पॉइंट गणना के ज़रिए सॉफ़्टवेयर 128-बिट विभाजन से बचने के लिए; `time` मॉड्यूल `micro` प्रदान करता है; `MinMax` एक O(1) स्लाइडिंग विंडो एक्स्ट्रीम-वैल्यू फ़िल्टर है। स्वयं डिलीवरी बेंडविड्थ का अनुमान लगाने की ज़रूरत हो तो, `DeliveryRateEstimator` और `RateSample`, `PktRateState` का सीधा उपयोग किया जा सकता है।

## प्रदर्शन मूल्यांकन विवरण

${ ./bench/detail.md }
