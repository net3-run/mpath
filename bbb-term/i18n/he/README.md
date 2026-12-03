# אוטומט מצב המסוף, סנכרון מצב וניבוי מקומי

`bbb-term` הוא מנוע מסוף ללא runtime וללא I/O חיצוני, המורכב מפאסר VT500/xterm/OSC, אלגוריתם הבדלי מסך, אפרוטוקול סנכרון מצב (SSP) וניבוי מקשים אדפטיבי, ומשתמש ב-[autozstd](https://crates.io/crates/autozstd) ו-[mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) לרישום והצפנת דחיסה.

השרת מפרש את פלט המסוף למצב רשת ומעביר רק תצלומי הבדלי מסך; הצדד, אפילו בהעברת חבילות, סיול או רשת בעיכוב גבוה, מתכנסים לתמונה אחידה.

## ביצועים

${ ./bench/overview.md }

## שימוש וממשקים

```rust
//! הדגמת `SspHost`, סנכרון חיתוכים ל-`SspClient`, הבדלי מסך וניבוי כניסה מקומי.

use std::time::{Duration, Instant};

use bbb_term::{
  PredictMode, PredictionEngine, Screen, SspClient, SspHost, decode_apply_diff, encode_diff_to_vec,
  render_ansi,
};
use mpath_codec::Reader;

fn main() -> aok::Result<()> {
  let start = Instant::now();
  let mut host = SspHost::new(80, 24);
  let mut client = SspClient::new(80, 24);
  let mut pred = PredictionEngine::new(PredictMode::Adaptive);
  pred.update_srtt(Duration::from_millis(60));

  // הצדד מציב מקשים בתור ומציג מיידית הצגה אדפטיבית-נבואית בשכבת התצוגה המקומית
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // ה-PTY הרחוק מצליח תווים ומארז חיתוכי מצב SSP דחוסים
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // הצדד שוקם חיתוכי מצב ומתכנס ניבויים מקומיים מאושרים
  let mut latest_ack = 0;
  for pkt in frag_li {
    if let Some(upd) = client.on_wire_fragment(&pkt)? {
      latest_ack = upd.echo_ack;
    }
  }
  pred.cull(
    client.screen(),
    latest_ack,
    start + Duration::from_millis(30),
  );

  // מקודד פריימי מצב טרומיים ומנגן מקומית, ואז מייצר רצפי בקרת ANSI לרענון המסוף
  let mut wire = Vec::new();
  encode_diff_to_vec(Some(&prev), client.screen(), &mut wire)?;
  let mut synced = prev.clone();
  decode_apply_diff(&mut synced, &mut Reader::new(&wire))?;

  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &synced, &mut ansi);
  assert!(!ansi.is_empty());
  Ok(())
}
```

### ניתוח מסוף ורשת מסך

- `VtParser::feed`: סורק קטעי ASCII מקופיים ניתנים להדפסה ורצפי CSI / OSC / SGR / DECRQM / פרוטוקול מקלדות Kitty / `DECSCUSR` ומעדכן את `Screen`; מטפל ברשומות תווים DEC, מצב `IRM`, מרחקים טאב קסומים, היצמדות גבולות `CUU`/`CUD` בתוך אזור גלילה, וכן מצבים כמו `?5` צבע הפוך, `?1007` מסך חלופי, `?1048` שמירת סמן וכו'.
- `Screen`: מחזיק זיכרון ראשי וגורם ואת אזור הגלילה; כל `Cell` קבוע ב-8 בתים, צבעים נשמרים ב-`StyleTable` משותף למסך, מסך 200×60 דורש כ-96 KiB.
- קלאסטר גרפמי: סימנים צרפתיים, `U+200D` מחבר אפס-רוחב, `U+FE0F` בוחר וריאנטים ודגלי אזור נשמרים שלמים בניתוח, בחישוב הבדלים ובצביירת ANSI; שורות טקסט סביר אינן מצרפות זיכרון נוסף.

### הבדלי מצב וצביירת רצפי מסוף

- `encode_diff_to_vec` / `decode_apply_diff`: קידוד/פיענוח פריימים טרומיים של אזורים מלוכלכים ברמת שורה והנחיות גלילה מינימליות.
- `render_ansi`: כתיבה ישירה ל-`Vec<u8>`, מציג רק את מינימום מיקום הסמן, החלפת צבעים, מחיקה מקומית ורצפי `REP` לתווים חוזרים; `DECSCNM` צבע הפוך ו-`?1007` מסך חלופי מסונכרנים עם המסוף החיצוני עם שינוי מצב.

### אפרוטוקול סנכרון מצב וניבוי כניסה

- `SspHost` / `SshClient`: מספק חלון מיזוג 8 ms, חיתוכי פריימים עם אי-הידור בהתאם למהירות קו, אישור התכנסות וסנכרון גודל מסוף; בתקופת פלט סנכרון `DEC 2026` נאספים פריימים שלמים, ואיבוד פריים מעדיף שידור חוזר מתצלום מאושר.
- `PredictionEngine`: תומך בארבעה מצבים: `Adaptive`, `Always`, `Never`, `Experimental`. כניסה בתוך שורה ומחיקת תו מזיזים את הטקסט שאחרי הסמן ימינה או שמאלה כשלם; שורות המכילות תווים רחבים או קלאסטרי גרפמיים נדרגות למצב כיסוי; תו חדש יורש את סגנון התא השמאלי, והסגנון האמיתי מתפשט רק לאחר אישור השרת. אי-התאמה מבטלת רק את דור הניבוי הרלוונטי ודורים מאוחרים יותר; בתרחישים ללא הצלחה כמו שדות סיסמה לא מתבצע אישור לעולם; לפני אישור הניבוי אינו נסגר (היסטרזיס), ובהיעדר אישור ממושך מוצג קו תחתון כרמז לעיכוב. `StatusBanner` יכול לצביר פס טיפוס על חיבור מחדש ורשת חלשה.

## פירוט בדיקות ביצועים

${ ./bench/detail.md }
