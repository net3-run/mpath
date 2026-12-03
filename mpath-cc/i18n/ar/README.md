# التحكم في الازدحام متعدد المسارات

يوفّر لكل مسار منطقي تحكّماً في الازدحام بلا إدخال/إخراج، بلا تخصيص ذاكرة، وبلا كائنات trait: المدخلات عيّنات التأكيد وفقدان الحزم وانتهاء المهلة، والمخرجات النافذة والإيقاع (pacing) وقرار الإرسال. يمرّر المستدِع الوقت عبر `Instant`، ولا يشغّل المتحكّم مؤقتات.

تحمل مسارات الاتصال الواحد كلٌّ على حدة مستقلةً. تُوزَّع الخوارزميات الأربع توزيعاً ثابتاً عبر `match`، ويمكن التبديل في الموقع أثناء التشغيل مع وراثة النافذة وRTT والبايتات العابرة وحالة الإيقاع.

## مقارنة الأداء

${ ./bench/overview.md }

## الاستخدام والواجهة

```rust
////! يُظهِر إرسال عيّنات التأكيد والحزم المفقودة، واستهلاك قرارات الإرسال، والتبديل في الموقع بين أنماط التحكم في الازدحام.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // تُبلِّغ طبقة النقل عن عيّنة تأكيد واحدة للمسار
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // يستعلم المجدوِل عن إتاحة الإرسال الحالية وعن سَقْف الاندفاع في دفعة واحدة
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // التبديل في الموقع أثناء التشغيل، مع الحفاظ على النافذة وRTT والبايتات العابرة وحالة الإيقاع
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // يُؤدّي حدث فقدان الحزم إلى تراجع نافذة Balanced
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // عند التبديل التالي تُورَّث النافذة المُصغَّرة بدلاً من إعادة بدء بطيء جديد
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### الإنشاء والتبديل

ينشئ `Congestion::new(mode, cfg, now)` متحكّماً بالنمط المحدّد، ويستخدم `with_default(cfg, now)` نمط `Highspeed`، و`new_with_tuning` يُحدّد إضافياً معاملات محرِّك السرعة العالية، و`from_core` يستعيد من `CoreState` قائم.

يُبدِّل `switch_mode(mode, now)` الخوارزمية في الموقع ويعيد `SwitchEvent` يتضمن النمط القديم والجديد والقيم المُورثة: `cwnd` و`ssthresh` و`srtt` و`min_rtt` و`inflight` و`pacing_rate`.

تُستخدم `mode` و`cfg` و`tuning` / `set_tuning` و`core_ref` / `into_core` للاستعلام أو نقل الحالة الداخلية.

### مدخلات الأحداث

تشمل حقول `AckSample` ما يلي: `now` و`pkt_num` و`acked_byte` و`rtt` و`ack_delay` و`delivered` و`delivered_time`؛ تُخصم `ack_delay` من تأخير الطابور. تُقدِّم `on_ack` تأكيداً واحداً، ويمكن لـ`on_ack_with` / `on_ack_rate` أن تُرفق عيّنة سرعة إضافية.

تُشير `persistent` في `LossSample` إلى أن جولة استعادة ما زالت لم تُصلَح. تُقدِّم `on_loss` حدث فقدان، وتُعلِّم `on_loss_detail(sample, repeat_loss)` الحزمة المعاد إرسالها كخسارة متكررة عبر `repeat_loss` (LADR)؛ الخسائر المتكررة داخل فترة التبريد لا تُنقِّص النافذة مرّتين.

يفرِّغ `on_timeout(now)` البايتات العابرة ويُنزل النافذة إلى الحدّ الأدنى ويعيد الاستكشاف. يتدبّر `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` علامات ازدحام ECN، وتُعيد `refund_spurious_loss(byte)` البايتات الخاسرة المُخطئ فيها.

### تسجيل الإرسال والاستعلام

يَسجِّل `on_sent(byte)` عدد البايتات المسلَّمة لبطاقة الشبكة، ويَسجِّل `on_sent_at(byte, now)` لحظة الإرسال معاً لحساب الإيقاع، ويَسجِّل `on_overhead_at` حجم الإرسال شامل نفقات الترويسة.

يعيد `decision(now)` كائن `SendDecision`:

- `can_send`: ما إذا كانت البايتات العابرة أقل من النافذة.
- `pacing_delay`: المدة المتبقّية حتى فتح نافذة الإيقاع التالية.
- `cwnd`، `inflight`: النافذة الحالية والبايتات العابرة.
- `burst_byte_max`: سَقْف الاندفاع الواحد، يُحسب بـ `min(سَقْف الإعداد، cwnd)`؛ في `Smooth` يُقيَّد إلى 8 KiB. لا يزال على المستدِع أخذ أصغر قيمة مع MTU المسار وسعة طابور الإرسال.

يعيد `pto()` تقدير مهلة إعادة الإرسال، وتساوي ثانية واحدة عند غياب العيّنات؛ يعيد `pacing_wait_for(byte, now)` وقت الانتظار المطلوب لإرسال عدد محدد من البايتات.

يعيد `snapshot()` كائن `CongestionSnapshot` يتضمن `mode` و`cwnd` و`ssthresh` و`srtt` و`min_rtt` و`inflight` و`pacing_rate` و`queue_delay` و`loss_ppm` و`state`. توفّر `cwnd` و`ssthresh` و`srtt` و`min_rtt` و`inflight` و`pacing_rate` و`state` و`loss_ppm` وصولاً سريعاً.

### الأنماط

| النمط       | الفكرة                                                                                        | الاستخدام                         |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | تقدير النطاق التردّدي وRTT الأدنى، والتناوب عبر ProbeBw مع استكشاف إنقاص النافذة عبر ProbeRtt | ملفات كبيرة، نسخ احتياطي          |
| `Smooth`    | تقريب تأخير الطابور إلى القيمة المستهدفة، مع تحديث دوري لخطّ الأساس RTT                       | تحديثات الخلفية، الفيديو، الألعاب |
| `Balanced`  | بدء بطيء، نمو تكعيبي، تراجع فقدان وفق RFC 9438 (beta = 0.7) مع فترة تبريد استعادة             | عام افتراضي                       |
| `Fixed`     | نافذة ثابتة وسرعة إيقاع ثابتة                                                                 | روابط محدودة، اختبارات حتمية      |

تُعدِّل `Highspeed` الإيقاع بناءً على نطاق التسليم، وتدرّج تأخير الطابور، ومنحنى الفقدان. إذا كان تأخير الطابور أقل من 10 ms ولا يتصاعد، يُعامل كفقدان عشوائي: تبقى النافذة ثابتة، ويُعوَّض الإيقاع إلى `النطاق / (1 - معدل الفقدان)` بسقف +25%، وتُستكمل الخسارة الفعلية عبر إعادة الإرسال الانتقائي. عند تمييز قطع حاوية ISP، يُثبَّت المعدّل المُقاس، ويُستكشف رفع الحدّ على سلّم `2x → 4x → 8x`.

يُحسب تأخير الطابور في `Smooth` بـ `rtt - min_rtt - ack_delay`؛ إذا لم يتجاوز الهدف ولم يتفاقم الفقدان، يُتخطّى النصف؛ يُحدَّث خطّ الأساس RTT بعد نافذة 60 ثانية. سَقْف الاندفاع الواحد ثابت 8 KiB.

يتجاهل `Fixed` تأثير التأكيدات والفقدان على النافذة، ويحدِّث الإحصاءات فقط؛ يستخدم المستند الجديد المعدّل الثابت من الإعداد، وعند التبديل إليه أثناء التشغيل يُستمر بالمعدّل الحالي للإيقاع.

### الإعداد

| الحقل                | القيمة الافتراضية | المعنى                              |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 بايت       | النافذة الابتدائية                  |
| `min_cwnd`           | 2 400 بايت        | الحدّ الأدنى للنافذة                |
| `max_cwnd`           | 64 MiB            | الحدّ الأقصى للنافذة                |
| `pacing_gain_ppm`    | 1 000 000         | مكسب الإيقاع، بوحدات جزء من المليون |
| `burst_byte_max`     | 64 KiB            | سَقْف الاندفاع الواحد               |
| `target_queue_delay` | 10 ms             | تأخير الطابور المستهدف في `Smooth`  |

في نمط `Fixed` يُعبِّر `pacing_gain_ppm` عن معدّل الإيقاع الثابت بالبايت في الثانية، وليس مكسباً. تُقيِّد `sanitized()` النافذة والتأخير المستهدف إلى نطاق معقول.

### الترميز/فكّ الترميز وأدوات العددية

تنفّذ `CongestionConfig` و`CongestionMode` و`CongestionState` و`CongestionSnapshot` واجهتا `Encode` و`Decode` في [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). يُرمَّز `Duration` كـ`u64` بالميروثانية، وتُرمَّز الأنماط والحالات كـ`u8`؛ قيم التعداد غير المعرَّفة تعيد خطأً. تُستخدم `SendDecision` و`HighspeedTuning` محلياً فقط ولا تدخل صيغة الخطّ.

توفّر وحدة `num` الدوال `mul_div` و`mul_div_ppm` و`mul_div_ns` و`byte_per_sec`، باستخدام عمليات حسابية ذات فاصلة ثابتة بعرض 64 بت لتجنّب القسمة البرمجية بعرض 128 بت؛ وتوفّر وحدة `time` الدالة `micro`؛ و`MinMax` هو مرشّح القيم القصوى والدنيا للنافذة المنزلقة بزمن O(1). عند الحاجة إلى تقدير عرض النطاق للتسليم بنفسك، يمكنك استخدام `DeliveryRateEstimator` و`RateSample` و`PktRateState` مباشرة.

## تفاصيل التقييمات الأدائية

${ ./bench/detail.md }
