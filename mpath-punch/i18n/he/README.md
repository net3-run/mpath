# תיאום פריצת NAT שאינו תלוי בזמן הריצה

`mpath-punch` אחראי לפתיחת שתי מסלולים מעבר ל-NAT: החלפת סוגי ה-NAT והכתובות המועמדות בין שני הצדדים, בחירת אסטרטגיית חיבור ישיר, חרוט, סימטרי או ממסר, ומסירת קישור שניתן להעביר ישירות למפגש לאחר הצלחת הבדיקה; כאשר UDP אינו זמין, ניתן לעבור לפתיחה מקבילה ב-TCP.

ה-`crate` עצמו אינו פוגע ב-socket או בשעון; כל ה-I/O מתבצע דרך `PunchHost`, וכל אותות השליטה מוזרמים דרך `PunchSignal`. לפיכך, אותה אסטרטגיה יכולה לפעול הן בזמן הריצה האמיתי של `hio` במסגרת [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio), והן במדור הסימולציה הדיטרמיניסטית [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## שימוש וממשק

```rust
//! הדגמה של בחירת אסטרטגיית פריצה לפי סוגי ה-NAT של שני הצדדים ושל אימות מנות בדיקת הפריצה.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // ל-NAT חרוט מול NAT סימטרי עם חיזוי אפשרי משתמשים בחיזוי פורט בצד הסימטרי
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // מנת הבדיקה קבועה בגודל 32 בתים, כוללת magic ו-CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // הצד השני מגיב ב-Pong עם ה-`nonce` שלו
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

הקוד המלא מופיע ב-[examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### בחירת אסטרטגיה

`select_punch_method(local, remote)` מצמצם את `NatType` של שני הצדדים ל-`UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), ולאחר מכן מחפש בטבלת ההחלטות את `PunchMethod`:

- `Direct`: שני הצדדים נמצאים ברשת הציבורית, חיבור ישיר.
- `Cone`: אחד הצדדים הוא פתוח, או ששני הצדדים חרוטים.
- `SymToCone`: שילוב חרוט וסימטרי.
- `BothEasySym`: שני הצדדים הם NAT סימטריים עם צעד חיזוי אפשרי.
- `TcpSimOpen`: הצד הקורא בוחר בנפרד ב-`TcpPuncher` כאשר מסלול ה-UDP אינו זמין; טבלת ההחלטות אינה מחזירה ערך זה.
- `RelayOnly`: צד אחד אינו ידוע או שהוא סימטרי קשה, ניתן להשתמש רק בממסר.

### `PunchProfile` וכתובות מועמדות

`PunchProfile` כולל את `nat`, את צעד החיזוי `stride`, את ה-`nonce` להכרעה בסכסוך, וכן עד `MAX_CANDIDATE_CNT` כניסות `Candidate`. כל `Candidate` מורכב מ-`LinkAddr`, מדרגת עדיפות ומסמן האם מדובר בכתובת מוחזרת. מיישם `Encode` / `Decode`, ולכן ניתן לכלול אותו ישירות בגוף הודעת שליטה.

### `PunchPacket`

מנת הבדיקה קבועה בגודל 32 בתים; לאחר ה-`magic` והגרסה מופיעים לפי הסדר `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, ובסוף 4 בתים של CRC32.

- `ping(session_token, sender_nonce, seq)` יוצר מנת בדיקה.
- `pong(local_nonce)` יוצר תגובה.
- `encode_to(buf)` כותב ל-`buf` ומחזיר את האורך.
- `decode_verify(pkt)` מאמת את האורך, את ה-`magic`, את הגרסה ואת CRC32.

### `PunchCoordinator`

תהליך מלא של תיאום פריצה אחת:

- `negotiate(signal, local, req_id)` מחליף `PunchProfile` בין הצדדים, קובע את `GlareRole` לפי ערך ה-`nonce`, ומחזיר את הפרופיל של הצד הרחוק, את השיטה שנבחרה ואת התפקיד.
- `run_strategy(peer_key, role, ctx, strategy)` מבצע את האסטרטגיה תחת הגנה של מנגנון השהיה, רשימה שחורה ונעילה הדדית לפריצת NAT סימטרי, ומחזיר `Vec<PunchedPath>`.

`resolve_glare` הוא הכרעה דיטרמיניסטית להשקת בו-זמנית. `PunchBackoff` מבצע שהייה אקספוננציאלית בהתאם למספר הכישלונות, `PunchBlacklist` חוסם זמנית את הצד השני לאחר כישלונות רצופים, ו-`SymPunchLock` מבטיח שרק פריצת NAT סימטרי כבדה אחת תפעל בכל רגע נתון.

### אסטרטגיות מובנות

- `ConePuncher`: לאחר החלפת הכתובות המועמדות שולח בדיקות בשני הכיוונים; מתאים ל-NAT חרוט.
- `SymPuncher`: `sym_to_cone()` לחרוט מול סימטרי, `both_easy_sym()` לשני צדדים סימטריים עם חיזוי אפשרי; בפנים משתמש ב-`PortSpray` לפיזור ניסיונות סביב הפורטים החזויים.
- `TcpPuncher`: משתמש באותו פורט מקומי כדי לבצע פתיחה מקבילה ב-TCP ולאמת את החיבור.

כולם מיישמים את `PunchStrategy` ומספקים את `method`, `signal_range`, `initiate` ו-`respond`, שנקראים על ידי `PunchCoordinator`.

### `PunchHost` ו-`PunchSignal`

`PunchHost` ממפה את ה-I/O ואת השעון: הקצאה ושחרור בופרים, קשירת UDP, קשירת מאגר פורטים, פתיחה מקבילה ב-TCP, המתנה, זמן נוכחי, הגדרת כתובת מוחזרת ו-TTL. היישומים האמיתיים מופיעים ב-`HioPunchHost` וב-`ObfsPunchHost` של `mpath-hio`, והיישום הסימולטיבי מופיע ב-`SimPunchHost`.

`PunchSignal` דורש רק שליחה וקבלה של `ControlMsg`. `CtlPunchSignal` יכול להתאים כל `mpath_ctl::ControlChannel` כערוץ אותות.

### `crate`ים קשורים

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): סוגי NAT וצעדי חיזוי.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): הודעות שליטה וערוצי אותות.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): אבסטרקציות של קישורים וכתובות.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): מארח socket אמיתי.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): מארח דטרמיניסטי וסימולציית NAT.
