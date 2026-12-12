# קישוריות דאטאגרם ללא תלות בזמן-הפעולה

מגדיר מודל קישור לרובד ההעברה, המופרד מיישום הסוקטים: `LinkAddr` / `LinkMeta` מתארים כתובת, MTU ויכולות; `AsyncLink` / `OwnedBuf` מתארים שליחה וקבלה אסינכרוניות המבוססות על החזרת בעלות הבופר.

מנוע רב-המסלולים בוחר את הקישור לפי `LinkAddr` ומחליט על עיבוד גושני, GSO, ECN וגילוי MTU לפי `LinkCaps`, מבלי שצריך לדעת אם הרובד התחתון הוא UDP, TCP, ממסר או לולאת זיכרון.

פורמט הקו מיושם על-ידי [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); המפעל האסינכרוני יכול להתחבר ל-[hio](https://atomgit.com/net3/hio).

## שימוש וממשק

```rust
//! הדגמת יצירה וקידוד-פירוק הלוך-חזור של `LinkAddr` ו-`LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // לאחר הקידוד, פירוק מאותו בופר אמור לשחזר את הכתובת במלואה
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // בעת קישור הקישור, מלאו את המטא-מידע הסטטי פעם אחת
  let meta = LinkMeta {
    id: LinkId(1),
    kind: LinkKind::UdpV4,
    caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV,
    mtu: 1472,
    gso_max_seg: 1,
    local: addr,
  };
  assert!(meta.kind.is_udp());
  Ok(())
}
```

### `LinkAddr` ו-`LinkMeta`

`LinkAddr` מייצג כתובות קישור שונות במערך אחיד: `kind`, `port_hint`, 16 בתים של `ip` (IPv4 מאוחסן כ-`::ffff:a.b.c.d`) ו-`scope_id`; הקידוד באורך קבוע הוא `ADDR_WIRE_LEN` בתים.

`unspec(kind)` יוצר כתובת מקום; `loopback_v4(port)` בונה כתובת קישור IPv4 לולאת חזרה ב-`127.0.0.1`, לשימוש במבחנים ובבסיסי לולאה; `from_socket_addr` / `from_tcp_addr` בונים מ-`SocketAddr`; `to_socket_addr` מחזיר תוצאה רק עבור כתובות UDP/TCP; `is_v4_mapped` בודק קידומת מיפוי IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` בודקים אם הכתובת ניתנת לניתוב גלובלי, תוך הדרת רשתות פרטיות, CGNAT, Fake-IP, לולאות חזרה, כתובות מקומיות וכתובות תיעוד; `mpath-pubip` ו-`mpath-doh` מנצלים שוב את אותה בדיקה.

`LinkMeta` הוא תיאור שאינו משתנה לאחר הקישור: מזהה הקישור `id`, סוג `kind`, יכולות `caps`, גבול חבילה יחידה `mtu`, מספר המקסימום של מקטעי GSO `gso_max_seg` וכתובת מקומית `local`.

### קידוד-פירוק IP אופציונלי

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` מקודדים קצה IPv4/IPv6 אופציונלי באמצעות תווית משפחה של בת אחד (`0` / `4` / `6`) + כתובת של 4/16 בתים; משמש לשימוש חוזר במסרי השליטה של `bbb` ו-`msync`.

### `LinkKind` ו-`LinkCaps`

`LinkKind` כולל `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` ו-`Custom`; `is_udp` / `is_tcp` / `is_socket` משמשים להסתעפות.

`LinkCaps` הוא ביט-יכולות מסוג `u16`:

- `BATCH_SEND` / `BATCH_RECV`: שליחה וקבלה גושניות.
- `GSO` / `GRO`: פירוק חיתוך בשליחה ואיחוד בקבלה.
- `ECN`: קריאה וכתיבה של תגיות ECN.
- `IPV6`: קישור IPv6.
- `LOCAL_ONLY`: זמין רק במכשיר המקומי.
- `RELIABLE_STREAM`: נשא זרם אמין ומסודר; מדלג על שחזור ברמת חבילה ועל בקרת עומס.
- `MULTIPLEX_RELAY`: פורמט מסגרת ריבוי-שידור בממסר.
- `MAY_FRAGMENT`: אי-אפשר להבטיח שאין פרגמנטציה; מדלג על גילוי MTU כלפי מעלה.

### `RxMeta`

מטא-מידע השלמת קבלה: `len` מספר הבתים התקפים, `src` כתובת הצד הנגדי, `gso_seg` מספר המקטעים המצומדים, `ecn` ביט ECN, `head` הזזת תחילת הטקסט הגלוי ו-`buf_idx` אינדקס התא. `plain` בונה ערך ברירת-מחדל ללא מידע פירוק.

### `AsyncLink` ו-`OwnedBuf`

`OwnedBuf` הוא מופשט בעלות של בופר מאוגד: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (מחזיר `false` אם הקיבולת אינה מספקת), `truncate`, `capacity`, וכן `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend` אופציונליים. `Vec<u8>` כבר מיישם מאפיין זה.

`AsyncLink<B: OwnedBuf>` אינו כרוך בזמן-הפעולה; ה-future המוחזר אינו כולל אילוץ `Send`:

- `meta`: מחזיר `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: לאחר שליחה או קבלה, מחזירים את הבופר; החזרה `(תוצאה, buf)`.
- `recv_meta_from(buf)`: עם `RxMeta` מצורף; `recv_meta_bytes` מקבל ישירות ל-`BytesMut`; סופי-קצה שאינם תומכים מחזירים `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: מסלול מהיר לא-חסום; `None` מציין `WouldBlock` או אי-תמיכה.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`：הקצאת מרחב לראש, אריזה במקום ושליחת המזנון המוכן.
