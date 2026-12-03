# کثیر راستوں کا ٹریفک کنجیشن کنٹرول

ہر منطقی راستے کے لیے بغیر I/O، بغیر میموری الائیکیشن، بغیر ٹریٹ آبجیکٹ کے کنجیشن کنٹرول فراہم کرتا ہے: انٹری کے طور پر تصدیق، پیکٹ لاس اور ٹائم آؤٹ کے نمونے، آؤٹ پٹ کے طور پر ونڈو، پیسنگ اور بھیجی کا فیصلہ۔ وقت کالر کے ذریعے `Instant` کے ذریعے موصول ہوتا ہے، کنٹرولر خود ٹائمر نہیں چلاتا۔

ایک ہی کنکشن کے کثیر راستے ہر ایک کا اپنا ان اسٹانس رکھتے ہیں۔ چار الگورتھم `match` کے ذریعے سٹیٹک ڈسپچ ہوتے ہیں، چلتے ہوئے میں جگہ پر موڈ تبدیل کیا جا سکتا ہے اور ونڈو، RTT، ان فلوٹ بائٹس اور پیسنگ اسٹیٹی ورثہ کی جاتی ہے۔

## کارکردگی کا موازنہ

${ ./bench/overview.md }

## استعمال اور انٹرفیس

```rust
//! تصدیق اور پیکٹ لاس کے نمونے سبمٹ کرنے، بھیجی کے فیصلوں کے استعمال اور کنجیشن کنٹرول موڈ میں جگہ پر سوئچ کا مظاہرہ۔

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // ٹرانسپورٹ لیول ایک راستے کی تصدیق نمونہ رپورٹ کرتا ہے
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // شیڈولر حاضرہ وقت پر بھیجی کے قابل ہونے اور سنگل بیچ برسٹ کی حد کے بارے میں پوچھتا ہے
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // چلتے ہوئے جگہ پر موڈ تبدیل، ونڈو، RTT، ان فلوٹ بائٹس اور پیسنگ اسٹیٹی برقرار رہتی ہے
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // پیکٹ لاس کا واقعہ Balanced ونڈو کو گھٹا دیتا ہے
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // دوبارہ سوئچ کرنے پر کم شدہ ونڈو ورثہ ہوتی ہے، نہ کہ نئے سے سلو سٹرٹ
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### تخلیق اور سوئچ

`Congestion::new(mode, cfg, now)` مقررہ موڈ کا کنٹرولر تخلیق کرتا ہے، `with_default(cfg, now)` `Highspeed` استعمال کرتا ہے، `new_with_tuning` اضافی طور پر ہائی سپیڈ انجن کے پیرامیٹرز مقرر کرتا ہے، `from_core` موجودہ `CoreState` سے بحال کرتا ہے۔

`switch_mode(mode, now)` جگہ پر الگورتھم تبدیل کرتا ہے اور `SwitchEvent` واپس کرتا ہے، جس میں پرانا موڈ، نیا موڈ اور ورثہ شدہ `cwnd`، `ssthresh`، `srtt`، `min_rtt`، `inflight`، `pacing_rate` شامل ہیں۔

`mode`، `cfg`، `tuning` / `set_tuning`، `core_ref` / `into_core` اندرونی اسٹیٹی کو پوچھنے یا منتقل کرنے کے لیے استعمال ہوتے ہیں۔

### ایونٹ انٹری

`AckSample` کے فیلڈز میں `now`، `pkt_num`، `acked_byte`، `rtt`، `ack_delay`، `delivered` اور `delivered_time` شامل ہیں؛ `ack_delay` کو کوالیٹنگ ڈیلی سے گھٹا جاتا ہے۔ `on_ack` ایک تصدیق سبمٹ کرتا ہے، `on_ack_with` / `on_ack_rate` اضافی ریٹ نمونے کے ساتھ استعمال ہو سکتے ہیں۔

`LossSample` کا `persistent` ایک ریکوری راؤنڈ میں ابھی تک ٹھیک نہ ہونے کی نشاندہی کرتا ہے۔ `on_loss` پیکٹ لاس سبمٹ کرتا ہے، `on_loss_detail(sample, repeat_loss)` `repeat_loss` کے ذریعے ری ٹرانسمیشن پیکٹ کے دوبارہ ضائع ہونے (LADR) کو نشاندہی کرتا ہے؛ ریکوری کوولنگ پیریڈ میں دہرا شدہ پیکٹ لاس ونڈو کو دوبارہ نہیں گھٹاتا۔

`on_timeout(now)` ان فلوٹ بائٹس صاف کرتا ہے، ونڈو کو نچلے حد تک گھٹا دیتا ہے اور دوبارہ پروب کرتا ہے۔ `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` ECN ٹریفک کنجیشن مارکرز کو پروسیس کرتے ہیں، `refund_spurious_loss(byte)` غلط طور پر ضائع قرار دے گئے بائٹس کو واپس کرتا ہے۔

### بھیجی کی رجسٹری اور پوچھنے

`on_sent(byte)` نیٹ ورک کارڈ کو دیے گئے بائٹس کی تعداد کو رجسٹر کرتا ہے؛ `on_sent_at(byte, now)` ساتھ ہی بھیجی کا وقت بھی ریکارڈ کرتا ہے، پیسنگ کیلنیشن کے لیے؛ `on_overhead_at` ہیڈر اوور ہیڈ سمیت بھیجی کی مقدار کو رجسٹر کرتا ہے۔

`decision(now)` `SendDecision` واپس کرتا ہے:

- `can_send`：ان فلوٹ بائٹس ونڈو سے کم ہیں۔
- `pacing_delay`：اگلی پیسنگ ٹائم ونڈو کھلنے میں اور کتنی رپت رہی ہے۔
- `cwnd`، `inflight`：حاضرہ ونڈو اور ان فلوٹ بائٹس۔
- `burst_byte_max`：سنگل برسٹ کی حد، `min(کنفیگ لیڈ، cwnd)` لیا جاتا ہے؛ `Smooth` اسے 8 KiB تک مزید سخت کرتا ہے۔ کالر کو پھر بھی راستے کے MTU اور ٹرانسمیشن کیو کے بقیہ سے کم ترین لینا ہوگا۔

`pto()` ری ٹرانسمیشن ٹائم آؤٹ کی تخمینہ واپس کرتا ہے، بغیر نمونے ایک سیکنڈ ہوتا ہے؛ `pacing_wait_for(byte, now)` مقررہ بائٹس بھیجنے کے لیے کتنی رپت ہونی چاہیے اسے واپس کرتا ہے۔

`snapshot()` `CongestionSnapshot` واپس کرتا ہے، جس میں `mode`، `cwnd`، `ssthresh`، `srtt`، `min_rtt`، `inflight`، `pacing_rate`، `queue_delay`، `loss_ppm` اور `state` شامل ہیں۔ `cwnd`، `ssthresh`، `srtt`، `min_rtt`، `inflight`، `pacing_rate`، `state`، `loss_ppm` کیلئے فوری رسائی دستیاب ہے۔

### موڈ

| موڈ         | اندازہ                                                                          | استعمال                       |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | بانڈویتھ اور کم از کم RTT کا تخمینہ، ProbeBw روٹیشن اور ProbeRtt ونڈو گٹاؤ پروب | بڑے فائلز، بیک اپ             |
| `Smooth`    | کوالیٹنگ ڈیلی کو ہدف قدر کے قریب لانا، دوری وار بنیادی RTT کی تازہ کاری         | بیک گراؤنڈ اپڈیٹ، ویڈیو، گیمز |
| `Balanced`  | سلو سٹرٹ، کیوبک گروتھ، RFC 9438 پیکٹ لاس گٹاؤ (beta = 0.7) اور ریکوری کوولنگ    | ڈیفالٹ عمومی                  |
| `Fixed`     | مقررہ ونڈو اور مقررہ پیسنگ ریٹ                                                  | محدود لنک، طے شدہ ٹیسٹ        |

`Highspeed` ڈیلیوریڈ بانڈویتھ، کوالیٹنگ ڈیلی گریڈینٹ اور پیکٹ لاس ڈھلانے کے حساب سے پیسنگ ایڈجسٹ کرتا ہے۔ جب کوالیٹنگ ڈیلی 10 ms سے کم ہو اور بڑھ رہی نہ ہو تو رینڈم لاس کے طور پر ٹریٹ کیا جاتا ہے: ونڈو متحرک نہیں، پیسنگ `بانڈویتھ / (1 - لوس ریٹ)` تک کاپنسیٹ کرتا ہے، سرحد +25%، اصل ضائع ہونا سیلیکٹیو ری ٹرانسمیشن سے پورا ہوتا ہے۔ ISP ٹوکن باکٹ کلنگ کی شناخت کے بعد اصل ماپنے والی ریٹ کو لاک کیا جاتا ہے، ریٹ لمٹ ہٹانے پر `2x → 4x → 8x` سٹیئر پروب کیا جاتا ہے۔

`Smooth` کی کوالیٹنگ ڈیلی `rtt - min_rtt - ack_delay` ہے، حد سے زیادہ نہ ہو اور پیکٹ لاس خراب نہ ہو تو گٹاؤ کو چھوڑ دیا جاتا ہے؛ بنیادی RTT 60 سیکنڈ ونڈو کے بعد تازہ کیا جاتا ہے۔ سنگل برسٹ کی حد 8 KiB پر مقرر ہے۔

`Fixed` تصدیق اور پیکٹ لاس کے ونڈو پر اثرات کو نظر انداز کرتا ہے، صرف سٹیٹسٹکس تازہ کرتا ہے؛ نیا ان اسٹانس کنفیگ میں مقررہ ریٹ استعمال کرتا ہے، چلتے ہوئے میں شامل ہوتے وقت حاضرہ پیسنگ ریٹ برقرار رکھتا ہے۔

### کنفیگوریشن

| فیلڈ                 | ڈیفالٹ ویلیو | مطلب                             |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 بائٹ  | ابتدائی ونڈو                     |
| `min_cwnd`           | 2 400 بائٹ   | ونڈو کی نچلی حد                  |
| `max_cwnd`           | 64 MiB       | ونڈو کی اوپری حد                 |
| `pacing_gain_ppm`    | 1 000 000    | پیسنگ گین، ایک ملین میں ایک یونٹ |
| `burst_byte_max`     | 64 KiB       | سنگل برسٹ کی حد                  |
| `target_queue_delay` | 10 ms        | `Smooth` کا ہدف کوالیٹنگ ڈیلی    |

`Fixed` موڈ میں `pacing_gain_ppm` مقررہ پیسنگ ریٹ کو ظاہر کرتا ہے، اکائی بائٹ فی سیکنڈ، اور گین نہیں۔ `sanitized()` ونڈو اور ہدف ڈیلی کو مناسب رینج میں کلب کر دیتا ہے۔

### کوڈیک اور نمبریکل ٹولز

`CongestionConfig`، `CongestionMode`، `CongestionState` اور `CongestionSnapshot` [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) کا `Encode` اور `Decode` نافذ کرتے ہیں۔ `Duration` مائیکرو سیکنڈ `u64` میں کوڈ ہوتا ہے، موڈ اور اسٹیٹ `u8` میں کوڈ ہوتے ہیں؛ تعریف نہ شدہ ایمونیم ویلیوز غلطی واپس کرتیں۔ `SendDecision` اور `HighspeedTuning` صرف مقامی استعمال کے لیے ہیں، لائن فارمیٹ میں شامل نہیں۔

`num` ماڈیول `mul_div`، `mul_div_ppm`، `mul_div_ns`، `byte_per_sec` فراہم کرتا ہے، اور سافٹ ویئر 128-بٹ تقسیم سے بچنے کے لیے 64-بٹ فکسڈ پوائنٹ حسابات استعمال کرتا ہے؛ `time` ماڈیول `micro` فراہم کرتا ہے؛ `MinMax` ایک O(1) سلائیڈنگ ونڈو انتہائی فلٹر ہے۔ جب ڈیلیوری بینڈوتھ کا خود اندازہ لگانا ضروری ہو تو براہ راست `DeliveryRateEstimator` اور `RateSample`، `PktRateState` استعمال کر سکتے ہیں۔

## کارکردگی کے بنچ مارک کی تفصیل

${ ./bench/detail.md }
