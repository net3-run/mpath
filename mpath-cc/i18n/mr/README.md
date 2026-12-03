# बहुमार्ग संकुलन नियंत्रण

प्रत्येक तार्किक मार्गाला I/O-मुक्त, अलोकेशन-मुक्त व trait object-मुक्त संकुलन नियंत्रण उपलब्ध करून देते: इनपुट म्हणून ACK, पॅकेट-लॉस व टायमआउट सॅम्पल, आउटपुट म्हणून विंडो, पेसिंग व प्रेषण-निर्णय. वेळ कॉलरकडून `Instant` स्वरूपात पसरवली जाते; नियंत्रक टायमर सुरू करत नाही.

एकाच कनेक्शनमधील अनेक मार्ग प्रत्येकी स्वतंत्र इन्स्टन्स धरून ठेवतात. चार अल्गोरिदम `match` द्वारे static dispatch होतात; चालू प्रक्रियेत जथ्यात बदल करून विंडो, RTT, इन-फ्लाई बायट व पेसिंग स्थिती वारसा करता येते.

## कार्यप्रदर्श तुलना

${ ./bench/overview.md }

## वापर व इंटरफेस

```rust
//! ACK व पॅकेट-लॉस सॅम्पल सबमिट करणे, प्रेषण-निर्णय वापरणे व जथ्यात संकुलन-नियंत्रण मोड बदलणे याचे DEMO.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // ॲम्पुट लेयर्डमधून एकदा मार्ग ACK सॅम्पल वरत
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // शेड्यूलरकडून सध्या प्रेषण शक्य आहे का व एकदाच्या बर्स्टची कमाल तपासले जाते
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // चालू प्रक्रियेत जथ्यात मोड बदल, विंडो, RTT, इन-फ्लाई बायट व पेसिंग स्थिती जतन
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // पॅकेट-लॉस घटना झाल्याने Balanced विंडो मागील पाठवली
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // पुन्हा बदल करताना कमी करलेल्या विंडो वारसा करतो, नवीन slow start करत नाही
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### निर्मिती व बदल

`Congestion::new(mode, cfg, now)` ने नमूद केलेल्या मोडचा नियंत्रक तयार करतो, `with_default(cfg, now)` मध्ये `Highspeed` वापरतो, `new_with_tuning` मध्ये हेलटस्पिड इंजिन पैरामीटर अधिक ठेवता येतात, `from_core` मध्ये अस्तित्वात असलेल्या `CoreState` मधून पुनर्स्थापित होते.

`switch_mode(mode, now)` ने जथ्यात अल्गोरिदम बदलून `SwitchEvent` परत देतो, ज्यात जुना मोड, नवीन मोड व वारसा केलेले `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate` समाविष्ट असते.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` यांनी अंतर्गत स्थिती चौकशी करण्यासाठी किंवा स्थानांतरित करण्यासाठी वापरल्या जातात.

### इव्हेंट इनपुट

`AckSample` चे क्षेत्र `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` व `delivered_time`; `ack_delay` क्वी विलंबातून वजा विले जाते. `on_ack` ने एकदाची ACK सबमिट करते, `on_ack_with` / `on_ack_rate` मध्ये अतिरिक्त रेट सॅम्पल जोडता येते.

`LossSample` मधील `persistent` हा पुनर्स्थापना राउंडमध्ये अजून दुरुस्त न झाल्याचे सूचित करतो. `on_loss` ने पॅकेट-लॉस सबमिट करते, `on_loss_detail(sample, repeat_loss)` मध्ये `repeat_loss` ने री-ट्रान्समिटेड पॅकेट पुन्हा हरवल्याचे (LADR) चिन्हांकित करते; पुनर्स्थापना कूलिंग-ओफ काळातील पुनरावृत्त लॉस विंडो पुन्हा कमी करत नाही.

`on_timeout(now)` ने इन-फ्लाई बायट साफ करते, विंडो किमान मर्यादेपर्यंत खाली नेते व पुनः प्रोल करते. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` ने ECN संकुलन चिन्ह प्रक्रिया करते, `refund_spurious_loss(byte)` ने चुकीने ओळखलेला पॅकेट-लॉस परत देतो.

### प्रेषण नोंद व चौकशी

`on_sent(byte)` NIC ला दिलेले बायट नोंदवते; `on_sent_at(byte, now)` एकत्र प्रेषण वेळ नोंदवते, पेसिंग गणनासाठी; `on_overhead_at` हेडर-सह प्रेषण नोंदवते.

`decision(now)` ने `SendDecision` परत देते:

- `can_send`: इन-फ्लाई बायट विंडो पेक्षा कमी आहेत का.
- `pacing_delay`: पुढील पेसिंग वेळ-विंडो उघडण्यासाठी किती प्रतीक्षा करावी लागते.
- `cwnd`, `inflight`: सध्याची विंडो व इन-फ्लाई बायट.
- `burst_byte_max`: एकदाची कमाल बर्स्ट, `min(संरचना-मर्यादा, cwnd)` घेते; `Smooth` पुन्हा 8 KiB पर्यंत कडक करते. कॉलरला मार्ग MTU व प्रेषण क्युअर विलंबीतून किमान घ्यावा लागतो.

`pto()` ने री-ट्रान्समिशन टायमआउट अंदाज परत देते, सॅम्पल नसल्यास एक सेकंड; `pacing_wait_for(byte, now)` ने नमूद केलेल्या बायट प्रेषणासाठी किती प्रतीक्षा लागेल ते परत देते.

`snapshot()` ने `CongestionSnapshot` परत देते, ज्यात `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` व `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` लवकर प्रवेश उपलब्ध करून देते.

### मोड

| मोड         | दृष्टिकोन                                                                        | वापरा                             |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | बँडविड्थ व कमीतकमी RTT अंदाज, ProbeBw चक्कर व ProbeRtt विंडो-अवनती प्रोल         | मोठ्या फाइल, बॅकअप                |
| `Smooth`    | क्वी विलंब उद्दिष्टाजवळ आणणे, कालांतरात बेसलाइन RTT रिफ्रेश                      | बॅकग्राउंड अपडेट, व्हिडिओ, गेमिंग |
| `Balanced`  | slow start, क्युबिक ग्रोथ, RFC 9438 लॉस-बॅकऑफ (beta = 0.7) व पुनर्स्थापना कूलिंग | डिफॉल्ट सामान्य                   |
| `Fixed`     | स्थिर विंडो व स्थिर पेसिंग दर                                                    | मर्यादित लिंक, निश्चित चाचणी      |

`Highspeed` ने डिलिव्हरी बँडविड्थ, क्वी विलंब gradient व लॉस slope वरून पेसिंग समायोजित करते. क्वी विलंब 10 ms पेक्षा कमी असून वाढत नसल्यास यादृच्छिक लॉस म्हणून काढले जाते: विंडो हलवत नाहीत, पेसिंग `बँडविड्थ / (1 - लॉस-दर)` यापर्यंत समायोजित, कमाल +25%, खरी लॉस selective retransmission ने पूर्ण होते. ISP टोकन-बकेट कॅप करणे ओळखल्यानंतर नोंदवलेली दर लॉक, मर्यादा काढल्यानंतर `2x → 4x → 8x` पद्धतीने प्रोल.

`Smooth` मधील क्वी विलंब = `rtt - min_rtt - ack_delay`; उद्दिष्ट ओलांडले नाही व लॉस पुरेसा वाढला नाही तर अर्धवट करणे वगळले जाते; बेसलाइन RTT 60 सेकंड विंडोनंतर रिफ्रेश. एकदाची कमाल बर्स्ट स्थिर 8 KiB.

`Fixed` मध्ये ACK व लॉस यांचा विंडोवर परिणाम दुर्लक्षित, फक्त सांख्यिकी अपडेट; नवीन इन्स्टन्स संरचनेतील स्थिर दर वापरतो, चालू प्रक्रियेत बदल करताना सध्याचा पेसिंग दर चालू ठेवतो.

### संरचना

| क्षेत्र              | डिफॉल्ट किंमत | अर्थ                            |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 बायट   | प्रारंभिक विंडो                 |
| `min_cwnd`           | 2 400 बायट    | विंडो किमान                     |
| `max_cwnd`           | 64 MiB        | विंडो कमाल                      |
| `pacing_gain_ppm`    | 1 000 000     | पेसिंग लाभ, दशलक्षातील एककाने   |
| `burst_byte_max`     | 64 KiB        | एकदाची कमाल बर्स्ट              |
| `target_queue_delay` | 10 ms         | `Smooth` चे उद्दिष्ट क्वी विलंब |

`Fixed` मोडमध्ये `pacing_gain_ppm` हा स्थिर पेसिंग दर दर्शवतो, एकक बायट प्रति सेकंद, लाभ नव्हे. `sanitized()` विंडो व उद्दिष्ट विलंब योग्य श्रेणीत क्लॅम्प करते.

### कोडिंग/डिकोडिंग व संख्यात्मक साधने

`CongestionConfig`, `CongestionMode`, `CongestionState` व `CongestionSnapshot` [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) मधील `Encode` व `Decode` अंमलबजावणी करतात. `Duration` चे कोडिंग microseconds `u64` मध्ये होते, मोड व स्थिती `u8` मध्ये; परिभाषित न केलेल्या enum मूल्ये त्रुटी परत देतात. `SendDecision` व `HighspeedTuning` फक्त स्थानिक वापरासाठी, वायर-फॉरमॅटमध्ये जातात नाहीत.

`num` मॉड्यूल `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec` प्रदान करतो, 64-बिट फिक्स्ड-पॉइंट अंकगणिताने सॉफ्टवेअर 128-बिट भागाकार टाळतो; `time` मॉड्यूल `micro` प्रदान करतो; `MinMax` हे O(1) स्लाइडिंग विंडो चरम-मूल्य फिल्टर आहे. डिलिव्हरी बँडविड्थ स्वतः अंदाज लावावी लागल्यास, `DeliveryRateEstimator` व `RateSample`, `PktRateState` थेट वापरता येतात.

## कार्यप्रदर्श मूल्यमापन तपशील

${ ./bench/detail.md }
