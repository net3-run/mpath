# کنترل ازدحام چندمسیره

برای هر مسیر منطقی، کنترل ازدحام بدون I/O، بدون تخصیص و بدون اشیاء trait ارائه می‌شود: ورودی نمونه‌های تأیید، افت بسته و مهلت، و خروجی پنجره، pacing و تصمیم ارسال. زمان توسط فراخواننده به‌صورت `Instant` ارسال می‌شود و کنترلر تایمری را فعال نمی‌کند.

چند مسیر یک اتصال هر کدام یک نمونه مستقل دارند. چهار الگوریتم با `match` به‌صورت استاتیک پخش می‌شوند؛ در حین اجرا می‌توان درجا تعویض کرد و پنجره، RTT، بایت‌های در راه و وضعیت pacing را به ارث برد.

## مقایسه عملکرد

${ ./bench/overview.md }

## کاربرد و رابط

```rust
//! نمونه ثبت تأیید و نمونه افت بسته، مصرف تصمیم ارسال و تعویض درجا حالت کنترل ازدحام.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // لایه انتقال یک نمونه تأیید مسیر را گزارش می‌کند
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // زمان‌بازار فعلی بودن ارسال و سقف تک‌بشیه‌ای را بررسی می‌کند
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // تعویض درجا حالت در حین اجرا، با حفظ پنجره، RTT، بایت‌های در راه و وضعیت pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // رویداد افت بسته باعث عقب‌نشینی پنجره Balanced می‌شود
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // هنگام تعویض مجدد، پنجره کاهش‌یافته به ارث می‌رسد، نه آروم‌شروع مجدد
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### ساخت و تعویض

`Congestion::new(mode, cfg, now)` کنترلر حالت مشخص را می‌سازد، `with_default(cfg, now)` از `Highspeed` استفاده می‌کند، `new_with_tuning` پارامترهای موتور پرسرعت را نیز مشخص می‌کند و `from_core` از `CoreState` موجود بازیابی می‌کند.

`switch_mode(mode, now)` الگوریتم را درجا تعویض کرده و `SwitchEvent` برمی‌گرداند که شامل حالت قدیمی، حالت جدید و `cwnd`، `ssthresh`، `srtt`، `min_rtt`، `inflight`، `pacing_rate` به ارث برده‌شده است.

`mode`، `cfg`، `tuning` / `set_tuning`، `core_ref` / `into_core` برای استعلام یا جابه‌جایی وضعیت داخلی استفاده می‌شوند.

### ورودی رویدادها

فیلدهای `AckSample` شامل `now`، `pkt_num`، `acked_byte`، `rtt`، `ack_delay`، `delivered` و `delivered_time` هستند؛ `ack_delay` از تأخیر صف کسر می‌شود. `on_ack` یک تأیید ثبت می‌کند و `on_ack_with` / `on_ack_rate` امکان افزودن نمونه نرخ اضافی را دارد.

`persistent` در `LossSample` نشان می‌دهد که یک دور بازیابی هنوز رفع نشده است. `on_loss` افت بسته را ثبت می‌کند و `on_loss_detail(sample, repeat_loss)` با `repeat_loss` نشانه‌گذاری می‌کند که بسته بازارسال‌شده بار دیگر از دست رفته است (LADR)؛ افت مکرر در دوره خنک‌سازی بازیابی پنجره را بار دیگر کاهش نمی‌دهد.

`on_timeout(now)` بایت‌های در راه را خالی می‌کند، پنجره را به حد پایین می‌رساند و مجدداً جست‌وجو می‌کند. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` نشانه‌های ازدحام ECN را مدیریت می‌کند و `refund_spurious_loss(byte)` افت بسته‌های کاذب را بازگردانی می‌کند.

### ثبت و استعلام ارسال

`on_sent(byte)` تعداد بایت‌های سپرده‌شده به کارت شبکه را ثبت می‌کند؛ `on_sent_at(byte, now)` لحظه ارسال را نیز ثبت می‌کند تا برای محاسبه pacing استفاده شود؛ `on_overhead_at` مقدار ارسال شامل سربار سربرگ را ثبت می‌کند.

`decision(now)` یک `SendDecision` برمی‌گرداند:

- `can_send` آیا بایت‌های در راه کمتر از پنجره هستند.
- `pacing_delay` تا باز شدن پنجره زمانی pacing بعدی چقدر باید صبر کرد.
- `cwnd`، `inflight` پنجره فعلی و بایت‌های در راه.
- `burst_byte_max` سقف تک‌بشیه‌ای، برابر با `min(سقف پیکربندی, cwnd)`؛ در حالت `Smooth` به 8 KiB محدودتر می‌شود. فراخواننده همچنان باید کمترین مقدار را با MTU مسیر و مازاد صف ارسال بگیرد.

`pto()` تخمین مهلت بازارسال را برمی‌گرداند که بدون نمونه یک ثانیه است؛ `pacing_wait_for(byte, now)` زمان لازم برای ارسال تعداد بایت مشخص را برمی‌گرداند.

`snapshot()` یک `CongestionSnapshot` برمی‌گرداند شامل `mode`، `cwnd`، `ssthresh`، `srtt`، `min_rtt`، `inflight`، `pacing_rate`، `queue_delay`، `loss_ppm` و `state`. دسترسی سریع به `cwnd`، `ssthresh`، `srtt`، `min_rtt`، `inflight`، `pacing_rate`، `state`، `loss_ppm` فراهم است.

### حالت‌ها

| حالت        | رویکرد                                                                                       | کاربرد                            |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | برآورد پهنای باند و حداقل RTT، چرخش بر اساس ProbeBw و جست‌وجوی کاهش پنجره با ProbeRtt        | فایل بزرگ، پشتیبان‌گیری           |
| `Smooth`    | نزدیک‌سازی تأخیر صف به مقدار هدف و تازه‌سازی دوره‌ای RTT پایه                                | به‌روزرسانی پس‌زمینه، ویدیو، بازی |
| `Balanced`  | آروم‌شروع، رشد مکعبی، عقب‌نشینی افت بسته مطابق RFC 9438 (beta = 0.7) و دوره خنک‌سازی بازیابی | پیش‌فرض عمومی                     |
| `Fixed`     | پنجره ثابت و نرخ pacing ثابت                                                                 | لینک محدود، تست قطعی              |

`Highspeed` با ترکیب پهنای باند تحویل‌داده‌شده، گرادیان تأخیر صف و شیب افت بسته، pacing را تنظیم می‌کند. وقتی تأخیر صف کمتر از 10 ms و در حال افزایش نباشد، افت تصادفی فرض می‌شود: پنجره تغییر نمی‌کند، pacing جبران تا `پهنای باند / (1 - نرخ افت)` است، حداکثر +25%، و افت واقعی با بازارسال انتخابی جبران می‌شود. پس از شناسایی برش سطل توکن ISP، نرخ اندازه‌گیری‌شده قفل می‌شود و با رفع محدودیت، جست‌وجو به‌صورت پلکانی `2x → 4x → 8x` انجام می‌شود.

تأخیر صف در `Smooth` برابر `rtt - min_rtt - ack_delay` است؛ اگر از حد تجاوز نکرده و افت بسته بدتر نشده باشد، نصف‌سازی رد می‌شود؛ RTT پایه پس از پنجره 60 ثانیه‌ای تازه می‌شود. سقف تک‌بشیه‌ای ثابت 8 KiB است.

`Fixed` اثر تأیید و افت بسته بر پنجره را نادیده می‌گیرد و فقط آمار را به‌روز می‌کند؛ نمونه جدید از نرخ ثابت پیکربندی استفاده می‌کند و هنگام تعویض در حین اجرا، نرخ pacing فعلی حفظ می‌شود.

### پیکربندی

| فیلد                 | مقدار پیش‌فرض | معنی                           |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 بایت   | پنجره اولیه                    |
| `min_cwnd`           | 2 400 بایت    | حد پایین پنجره                 |
| `max_cwnd`           | 64 MiB        | حد بالای پنجره                 |
| `pacing_gain_ppm`    | 1 000 000     | بهره pacing، بر حسب یک‌میلیونم |
| `burst_byte_max`     | 64 KiB        | سقف تک‌بشیه‌ای                 |
| `target_queue_delay` | 10 ms         | تأخیر صف هدف در `Smooth`       |

در حالت `Fixed`، `pacing_gain_ppm` نرخ pacing ثابت را بر حسب بایت بر ثانیه نشان می‌دهد، نه بهره. `sanitized()` پنجره و تأخیر هدف را به بازه معقول محدود می‌کند.

### رمزگذاری/رمزگشایی و ابزار عددی

`CongestionConfig`، `CongestionMode`، `CongestionState` و `CongestionSnapshot` از `Encode` و `Decode` در [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) پیروی می‌کنند. `Duration` به صورت `u64` میکروثانیه رمزگذاری می‌شود، حالت و وضعیت به `u8`؛ مقادیر شمارنده تعریف‌نشده خطا برمی‌گردانند. `SendDecision` و `HighspeedTuning` فقط به‌صورت محلی استفاده می‌شوند و در فرمت سیمی نیستند.

ماژول `num` توابع `mul_div`، `mul_div_ppm`، `mul_div_ns` و `byte_per_sec` را ارائه می‌دهد و با محاسبات عدد ثابت ۶۴ بیتی از تقسیم نرم‌افزاری ۱۲۸ بیتی جلوگیری می‌کند؛ ماژول `time` تابع `micro` را ارائه می‌دهد؛ `MinMax` فیلتر حدّ اقل و حدّ اکثر پنجره‌ی لغزنده با پیچیدگی O(1) است. اگر نیاز به برآورد مستقل پهنای باند تحویل دارید، می‌توانید مستقیماً از `DeliveryRateEstimator` و `RateSample`، `PktRateState` استفاده کنید.

## جزئیات ارزیابی عملکرد

${ ./bench/detail.md }
