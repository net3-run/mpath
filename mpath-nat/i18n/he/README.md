# סיווג התנהגויות NAT וקידוד/פירוק STUN

`mpath-nat` היא ספריית זיהוי NAT ללא פעולות I/O: היא מארגנת את כתובות ההטלה שהתקבלו מגישושי STUN ל-9 סוגי התנהגויות NAT, וקובעת לפי הסטייה בפורט אם NAT סימטרי ניתן לחיזוי ואם אפשר לפתוח בו חור ישירות.

אותה crate מספקת גם קידוד ופירוק של הודעות Binding של STUN לפי RFC 5389, ניתוח הודעות מיפוי פורטים של NAT-PMP ו-PCP, וכן EWMA וחישובי השהיה מתגברת לשימוש משותף בגישושים מקבילים.

## שימוש וממשק

```rust
//! הדגמה של קידוד ופירוק הודעות Binding של STUN וסיווג התנהגויות NAT.

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // מקודדים בקשה וקוראים אותה בחזרה כדי לוודא שה-FINGERPRINT והשדות תואמים
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // בונים תגובה המכילה כתובת הטלה ומפרקים אותה
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // קובעים את התנהגות ה-NAT לפי התצפיות: כתובת ההטלה לא השתנתה ולא התקבלה תגובה של החלפת IP/פורט
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

הקוד המלא מופיע ב-[examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs).

### `NatType`

היטל בעל 9 ערכים, התואם ל-RFC 5780 ול-NAT סימטרי בעל צעד ניתן לחיזוי:

- `OpenInternet`: כתובת ה-IP הציבורית המקומית זהה לכתובת ההטלה.
- `NoPat`: כתובת IP ציבורית, אך הפורט שונה ביחס 1:1.
- `FullCone`, `Restricted`, `PortRestricted`: NATים חרוטיים עם הטלה בלתי תלויה בנקודת הקצה; ההבדל ביניהם הוא בתנאי הסינון של התעבורה הנכנסת.
- `Symmetric`: פורט ההטלה משתנה לפי כתובת היעד, והסטייה אינה ניתנת לחיזוי.
- `SymUdpFirewall`: מאפשרת רק תעבורה ליעדים שכבר נרשמו בפעילות יוצאת; כתובת ההטלה עצמה אינה משתנה לפי היעד.
- `SymmetricEasyInc`, `SymmetricEasyDec`: הפורט גדל או קטן לפי צעד קבוע חיובי/שלילי, ולכן ניתן לחזותו ולהשתמש בו לזריקת פורטים.

סיוע לסיווג: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric`. סריאליזציה באמצעות `as_u8` / `from_u8`, יישום `Encode` / `Decode`.

### `NatClassifier`

`NatProbeInput` מקבל את כל התצפיות הגולמיות של בדיקה אחת:

- `local_addr`: כתובת הקישור המקומית.
- `mapped_primary`: הכתובת החיצונית שדיווח עליה קצה ה-STUN הראשי.
- `mapped_other`: ההתאמה שהתקבלה מבקשת ה-socket המקומי אותו לקצה STUN שני.
- `mapped_stun_li`: מספר התאמות STUN בלתי-תלויות, שנרשמו לפי סדר השאילתות.
- `recv_change_ip_port`, `recv_change_port`: האם התגובה להחלפת IP / להחלפת פורט לפי RFC 5780 הגיעה.
- `port_sample_li`: פורטים שהותאמו מקישורים רצופים רבים, המשמשים להסקת גודל הצעד.

`NatClassifier::classify(&input)` מחזיר `NatReport { nat, mapped, stride }`. `stride` הוא גודל צעד הפורט שהוסק; אם אי־אפשר להסיקו, הוא 0.

### הודעות STUN

`StunReq` מייצג Binding Request, והשדות הם `tx_id` בן 12 בתים, `change_ip`, `change_port` ו-`add_fingerprint`. `encode_to(&mut buf)` כותב את ההודעה ומחזיר את אורכה; `decode_from(pkt)` מאמת את ה-magic cookie ואת FINGERPRINT. `StunResp` נושא שני קצות אופציונליים, `mapped` ו-`other`, ובעל אותן ממשקי קידוד ופירוק.

### התאמת פורטים

- `MapRequest` + `MapProtocol`: `encode_natpmp` יוצר בקשת NAT-PMP, ו-`encode_pcp` יוצר בקשת PCP.
- `decode_natpmp_map` / `decode_pcp_map`: מנתחים את התגובה ומקבלים `MapLease` או `PcpMapResponse`.
- `renew_after_sec`: מחשב את זמן החידוש לפי משך השכירות.

### הערכת השהיה

`EwmaRtt` משתמש ב-`record_ok(rtt_us)` לצמצום דגימות מוצלחות (alpha הוא 1/4), ב-`record_fail(now_ns)` להתרחקות מעריכית למצב קירור, וב-`in_cooldown` לבדיקה אם עדיין במצב קירור.

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` לוקח את ה-p75 של ה-RTT, מכפיל ב-1.5 ומגביל בטווח הנתון, לשמש כהשהיית גידור לבקשות מקבילות; אם אין דגימות, מחזיר `fallback`.

### crates קשורים

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): קריאה וכתיבה ביינארי וכן `Encode` / `Decode`.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): בוחר אסטרטגיית פריצה לפי תוצאות הסיווג.
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): מדמה שערי NAT בעלי 9 מצבים.
