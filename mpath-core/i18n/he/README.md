# פרוטוקול העברה אמין רב-נתיבים

`MpSession` הוא מכונת מצבים להעברה אמנה רב-נתיב ללא I/O: הקורא מזין פקטי דאטא־גרם שנתפסו וערכי `Instant` ומשולף ממנה פקטי דאטא־גרם הממתינים לשליחה. יד, מרחב מספרי חבילות עצמאי לכל נתיב, שידור מחדש סלקטיבי בין נתיבים, תזמון פלגות ובקרת גודש - כל אלו מתבצעים בתוך מכונת המצבים.

באותו שיח ניתן לבחור ערוץ שידור של `Control` / `Highspeed` / `Smooth` לפי פלגה; כל נתיב נושא ערוצי בקרת גודש - מהיר וחלק. נתיבים ניתן להוסיף, להפסיק, לקחת בהם חזרה במקום ולחבר מחדש, למערכות רב-כרטיסי רשת, גלישה וחיבור חלופי.

הגרעין אינו תלוי ב־runtime אסינכרוני. פורמט הקו משתמש ב־[mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), אלגוריתמי הגודש משתמשים ב־[mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), דרייבר אסינכרוני ראו ב־[mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ו־[hio](https://atomgit.com/net3/hio).

## ביצועים

${ ./bench/overview.md }

## שימוש וממשקים

```rust
//! הדגמת הקמת שני ציבורי `MpSession` ללא runtime בתור חזרה על זיכרון, והחלפת נתונים.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // שליפת פקטי דאטא־גרם הממתינים לשליחה במחזור הנוכחי, העברת כל חבילה לצד השני
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // השרת ממיר מראש את הפורט המקומי, הצד הלקוחי מוסיף באופן יזום את נתיב השרת
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // יד הלוך־חזרה עד ששני הצדדים נכנסים למצב Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // פתיחת פלגה מהירה מוסדרת, כתיבה ולקבוע
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // הנעת הצד השני להרכבה מחדש, שליפת גושים מלאים
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` יוצר שיח; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` - שאילתת מצב חיבור.

ממשקי קלט נתונים: `on_datagram(path_id, &[u8], now)` ו־`on_datagram_bytes(path_id, Bytes, now)` ללא העתקה, ערך ההחזר הוא מספר הבייטים שהצורכו. ממשקי פלט: `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, או `poll_transmit_into` של `TxSink` לכתיבה במקום בפיגורון הלקוח. `next_timer(now)` מחזיר את רגע הדרייב הבא.

ממשקי פלגה: `open_stream(class, ordered)` יוצר פלגה, `queue_send` / `queue_send_or_return` כותבים, `finish_stream` סוגר שליחה, `poll_chunk` שולף `Chunk { stream, data, fin }`, `set_stream_class` מחליף ערוץ לפלגה פעילה במקום.

דאטא־גרמים לא־אמינים ברמת השיח מטופלים ב־`max_datagram_payload`, `queue_datagram` ו־`poll_datagram`.

### ניהול נתיבים

`add_path` / `add_path_with_caps` / `add_path_with_meta` מוסיפים נתיב ומחזירים את מספר הנתיב. `add_path_with_meta` בוחר MTU התחלתי וגבול חריגה לפי משפחת כתובות: IPv4 מתחיל מ־1340 בייט, גבול 1472; IPv6 מתחיל מ־1200 בייט, גבול 1452; רמז פריים ענק עד 8972. עם `MAY_FRAGMENT` מחמיצים חריגה כלפי מעלה; אם נתמכת אי־פירוק, `on_path_emsgsize` מצמצם את הגבול העליון ב־RTT אפס, ואז חרית כלפי מעלה לפי צעדי plateau והפסקה מוקדמת. כשחבילות קטנות עובדות אך גדולות נופלות ברצף, זוהה שחור, מוריד ל־1200 וחוזר על חריגה עם backoff של 3, 8, 15, 30 שניות.

- `add_path_at` לוקח חזרה במקום את תאי slot שפוטר, בעתק חדש, תוך שמירת מצב מספרי חבילות הקו.
- `retire_path` / `retire_stale_path` מפעילים נתיב ספציפי או נתיב ללא תגובה לאורך זמן; `free_path_slot_cnt` שואל על תאי slot זמינים.
- `rebind_path` מחבר מחדש את הצד השני לאחר שינוי כתובת; `find_rebind_path` מאתר נתיב שאפשר לחבר מחדש.
- `on_path_lost` סומן נתיב כנעלם; `drain_path` סוגר לאחר ביטול חבילות בדרך.
- `register_peer_addr` / `is_known_peer` מנהלים כתובות צד־שני מקובלות; `observed_addr` / `announce_observed_addr` מטפלים בכתובת תצפית NAT.

### פלגות, גודש ודאטא־גרמים

`StreamClass` מפרק ל־`Control` (איתות וקטלוג), `Highspeed` (כמות קדמייה) ו־`Smooth` (רקע והשהיה נמוכה); סדר התזמון הוא `Control > Highspeed > Smooth`, ל־`Smooth` שמור מטה מניעת רעב. `set_congestion_mode(mode, now)` מחליף את מצב `mpath-cc` בכלל הנתיבים הלא־אמינים.

`PathState` הוא `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` קובע אם עדיין ניתן לשאת תעבורה. `CloseReason` מבחין בין סגירה תקינה, תום זמן, עומס, שגיאת פרוטוקול, דחייה, אי־תאימות גרסה ואי־תאימות שיח.

### ניטור

`stats()` מחזיר `SessionStats` הכולל מצב, מספר שיח, מספר נתיבים, נתיבים פעילים, חלון ובייטים ב־inflight, קצב אספקה וקצב pacing, `srtt` מינימלי, השהיית תור מקסימלית, קצב אובדן חבילות גרוע ביותר, מספר חבילות שידור מחדש, זיכרון קליטה ותור שידור.

`path_stat_into(&mut Vec<PathStat>)` ממלא תצלום לכל נתיב, שדות כוללים `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` מספקים שאילתת שדה בודד.

### פורמט קו ו־FEC

מודול `wire` יוצא כותרת חבילה ב־11 בייט, פריימים קומפוזטיביים, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` ו־`PacketKind`, ניתן לבנות או לבדוק חבילות בלעדיין שיח.

מודול `fec` יוצא `FecEncoder`, `FecDecoder` ו־`FecParityFrame`, מספק תיקון קדמה חלקי מחוץ לשיח; `fec_group_len` ו־`fec_parity_cnt` של `MpConfig` בקרת יחס ברירת המחדל בתוך השיח.

### הגדרה

| שדה                                | ערך ברירת המחדל | משמעות                              |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472     | MTU התחלתי ועליון                   |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB  | חלון השיח                           |
| `path_max`                         | 32              | גבול נתיבים                         |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16       | השהיית אמות ותדר ACK                |
| `keepalive` / `idle_timeout`       | 15 s / 60 s     | שמירה על חיבור ותום זמן חוסר פעילות |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0           | אורך קבוצת FEC ומספר חבילות פריטיטי |
| `cc`                               | ברירת המחדל     | הגדרת בקרת גודש לנתיב               |

## פירוט בדיקות ביצועים

${ ./bench/detail.md }
