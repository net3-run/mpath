# בקרת גודש מרובת־נתיבים

מספק בקרת גודש ללא I/O, ללא הקצאות זיכרון וללא אובייקטי trait לכל נתיב לוגי: הקלט הוא דגימות של אישורים, אובדן מנות ופקיעות זמן, והפלט הוא חלון, pacing והחלטות שיגור. הזמן מועבר על ידי הצד הקורא באמצעות `Instant`, והבקר אינו מפעיל טיימרים.

לכל אחד מהנתיבים המרובים באותו חיבור יש מופע עצמאי. ארבעת האלגוריתמים מנותבים סטטית באמצעות `match`, וניתן להחליף ביניהם בזמן ריצה ולרשת את מצבי החלון, ה-RTT, הבתים שבדרך וה-pacing.

## השוואת ביצועים

${ ./bench/overview.md }

## שימוש וממשק

```rust
//! הדגמת דיווח על דגימות אישור ואובדן, צריכת החלטות שיגור והחלפת מצב בקרת הגודש בזמן ריצה.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // שכבת התעבורה מדווחת על דגימת אישור אחת של הנתיב
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // המתזמן בודק אם ניתן לשדר כעת ומהי מגבלת הפרץ של קבוצה אחת
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // החלפת מצב בזמן ריצה תוך שמירה על החלון, ה-RTT, הבתים שבדרך ומצב ה-pacing
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // אירוע אובדן גורם לחלון של Balanced לסגת
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // בהחלפה נוספת יורשים את החלון המצומצם, במקום להתחיל שוב בהתחלה איטית
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### בנייה והחלפה

`Congestion::new(mode, cfg, now)` יוצר בקר במצב שצוין, `with_default(cfg, now)` משתמש ב-`Highspeed`, `new_with_tuning` מאפשר לציין גם פרמטרים של מנוע המהירות הגבוהה, ו-`from_core` משחזר מ-`CoreState` קיים.

`switch_mode(mode, now)` מחליף את האלגוריתם במקום ומחזיר `SwitchEvent`, הכולל את המצב הישן, את המצב החדש ואת הערכים שעברו בירושה: `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`.

`mode`, `cfg`, `tuning` / `set_tuning`, `core_ref` / `into_core` משמשים לתשאול או להעברת המצב הפנימי.

### קלט אירועים

שדות `AckSample` כוללים את `now`, `pkt_num`, `acked_byte`, `rtt`, `ack_delay`, `delivered` ואת `delivered_time`; `ack_delay` מופחת מהשהיית התור. `on_ack` מגיש אישור בודד, ואילו `on_ack_with` / `on_ack_rate` יכולים לכלול דגימות קצב נוספות.

השדה `persistent` של `LossSample` מציין שהאובדן לא תוקן גם לאחר סבב שחזור אחד. `on_loss` מגיש אירוע אובדן, ו-`on_loss_detail(sample, repeat_loss)` משתמש ב-`repeat_loss` כדי לסמן שמנה ששודרה מחדש אבדה שוב (LADR); אובדן חוזר בתקופת הצינון של השחזור אינו מקטין שוב את החלון.

`on_timeout(now)` מאפס את הבתים שבדרך, מוריד את החלון לגבול התחתון ומפעיל בדיקה מחדש. `on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` מטפלים בסימוני הגודש של ECN, ו-`refund_spurious_loss(byte)` מזכה בגין אובדן שאובחן בטעות.

### רישום שיגורים ותשאול

`on_sent(byte)` רושם את מספר הבתים שהומסרו לכרטיס הרשת; `on_sent_at(byte, now)` רושם גם את מועד השיגור לצורך חישוב ה-pacing; `on_overhead_at` רושם את נפח השיגור כולל תקורת הכותרות.

`decision(now)` מחזיר `SendDecision`:

- `can_send`: האם מספר הבתים שבדרך קטן מהחלון.
- `pacing_delay`: כמה זמן יש עוד להמתין עד לפתיחת חלון הזמן הבאה של ה-pacing.
- `cwnd`, `inflight`: החלון הנוכחי והבתים שבדרך.
- `burst_byte_max`: מגבלת הפרץ לשיגור יחיד, הערך הוא `min(מגבלת התצורה, cwnd)`; `Smooth` מצמצם אותה עוד ל-8 KiB. הצד הקורא עדיין צריך לקחת את הערך המינימלי מול ה-MTU של הנתיב והמקום הפנוי בתור השיגור.

`pto()` מחזיר הערכה של זמן הקצוב לשידור מחדש, ובהיעדר דגימות הערך הוא שנייה אחת; `pacing_wait_for(byte, now)` מחזיר את משך ההמתנה הנדרש לשיגור מספר הבתים שצוין.

`snapshot()` מחזיר `CongestionSnapshot`, הכולל את `mode`, `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `queue_delay`, `loss_ppm` ואת `state`. `cwnd`, `ssthresh`, `srtt`, `min_rtt`, `inflight`, `pacing_rate`, `state`, `loss_ppm` מספקים קיצורי גישה.

### מצבים

| מצב         | גישה                                                                                       | שימוש                                |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | אומד רוחב פס ו-RTT מינימלי, עובר בסבב ProbeBw ומבצע בדיקת ProbeRtt להקטנת החלון            | קבצים גדולים, גיבויים                |
| `Smooth`    | מביא את השהיית התור אל ערך היעד ומרענן מעת לעת את ה-RTT הבסיסי                             | עדכוני רקע, וידאו, משחקים            |
| `Balanced`  | התחלה איטית, גידול ממעלה שלישית, נסיגה בעקבות אובדן לפי RFC 9438 (beta = 0.7) וצינון שחזור | ברירת מחדל לשימוש כללי               |
| `Fixed`     | חלון קבוע וקצב pacing קבוע                                                                 | קישורים מוגבלים, בדיקות דטרמיניסטיות |

`Highspeed` משלב את רוחב הפס של המסירה, את הגרדיאנט של השהיית התור ואת שיפוע האובדן כדי לכוונן את ה-pacing. כאשר השהיית התור נמוכה מ-10 ms ואינה עולה, האובדן מטופל כאקראי: החלון אינו משתנה, וה-pacing מתוגבר ל-`רוחב פס / (1 - שיעור האובדן)`, בתקרה של +25%, ואובדן אמיתי מושלם באמצעות שידור מחדש סלקטיבי. לאחר זיהוי קיטzוץ של דלי אסימונים על ידי ספק האינטרנט, הקצב הנמדד ננעל; כאשר מגבלת הקצב מוסרת, מתבצעת בדיקה במדרגות `2x → 4x → 8x`.

השהיית התור של `Smooth` היא `rtt - min_rtt - ack_delay`; כאשר אין חריגה והאובדן אינו מחמיר, הוא מדלג על ההקטנה לחצי. ה-RTT הבסיסי מתרענן לאחר חלון של 60 שניות. מגבלת הפרץ לשיגור יחיד קבועה על 8 KiB.

`Fixed` מתעלם מהשפעת האישורים והאובדן על החלון ומעדכן רק נתונים סטטיסטיים; מופע חדש משתמש בקצב הקבוע שבתצורה, וכאשר עוברים אליו בזמן ריצה הוא ממשיך עם קצב ה-pacing הנוכחי.

### תצורה

| שדה                  | ברירת מחדל  | משמעות                                  |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 בתים | חלון התחלתי                             |
| `min_cwnd`           | 2 400 בתים  | הגבול התחתון של החלון                   |
| `max_cwnd`           | 64 MiB      | הגבול העליון של החלון                   |
| `pacing_gain_ppm`    | 1 000 000   | מקדם pacing, ביחידות של חלק אחד למיליון |
| `burst_byte_max`     | 64 KiB      | מגבלת הפרץ לשיגור יחיד                  |
| `target_queue_delay` | 10 ms       | השהיית התור המיועדת של `Smooth`         |

במצב `Fixed`, השדה `pacing_gain_ppm` מציין קצב pacing קבוע, ביחידות של בתים לשנייה, ולא מקדם. `sanitized()` מגביל את החלון ואת השהיית היעד לטווחים סבירים.

### קידוד, פענוח וכלי מספריים

`CongestionConfig`, `CongestionMode`, `CongestionState` ו-`CongestionSnapshot` מממשים את `Encode` ואת `Decode` של [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec). `Duration` מקודד כמספר מיקרו־שניות מסוג `u64`, והמצב והמצב הפנימי מקודדים כ-`u8`; ערכי enum לא מוגדרים מחזירים שגיאה. `SendDecision` ו-`HighspeedTuning` משמשים מקומית בלבד ואינם נכללים בפורמט הקו.

מודול `num` מספק את `mul_div`, `mul_div_ppm`, `mul_div_ns`, `byte_per_sec`, באמצעות אריתמטיקת נקודה קבועה של 64 סיביות כדי להימנע מחלוקת 128 סיביות בתוכנה; מודול `time` מספק את `micro`; `MinMax` הוא מסנן ערכי קיצון בחלון מחליק ב־O(1). כאשר יש צורך להעריך בעצמך את רוחב הפס של המסירה, אפשר להשתמש ישירות ב־`DeliveryRateEstimator`, ב־`RateSample` וב־`PktRateState`.

## פירוט מבחני הביצועים

${ ./bench/detail.md }
