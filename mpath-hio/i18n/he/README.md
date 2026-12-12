# שכבת התאמה להעברת רב־נתיב מבוססת hio

`mpath-hio` מחבר את סשני ה־[mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) של sans-I/O אל רנטיים ה־[hio](https://atomgit.com/net3/hio).

משימת reactor אחת מחזיקה את מצב הסשן, מספר משימות שידור וקליטה מפעילות את הקישורים התחתונים, וקוראים בין־חוטים מנהלים קשר עם ה־reactor דרך מטעני פרסה גבוליים. ה־crate הזה מבצע התאמה בלבד: בריכת דפים ללא העתקה, נושאי UDP/TCP, ריבוי־ערוצים על פורט משותף ומיזם חפירה, ללא יישום מחדש של הרנטיים ותזמון hio.

## השוואת ביצועים

${ ./bench/overview.md }

## שימוש ומנזפונים

```rust
//! הדגמת הקמת סשן רב־נתיב UDP על שני קישורים ברנטיים hio ומעבר של זרם אחד.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // צד השרת קושר שני קישורי UDP על פורט 0; הפורט נכנס לפעילות בפועל רק לאחר accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // צד הלקוח קושר שני קישורים לכתובת זהה ומקים שני נתיבים סימטריים לפי הכתובת האמיתית של השרת
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // פתיחת זרם מסודר מהיר, שליחה ולאחר מכן סגירת כיוון הכתיבה עם FIN מיידי
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("נקלטו {} בתים", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

לקוד המלא ראו ב־[examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` ו־`LocalSlabPool`

`SlabPage` הוא דף חוזר לשימוש מתוך arena מקומי־חוט, `SLAB_CAP` הוא 2 KiB. הוא מיישם `mpath_link::OwnedBuf` ושומר על מקום מיועד באמצעות מד cursor בראש:

- `clear` / `copy_from` / `try_copy_from`: כתיבה מחדש של התוכן באותו חלק זיכרון.
- `reserve_head` / `advance` / `unadvance`: הוספת וסילוק header במקום על הקישור, ללא העברת עומס.
- `prepare_for_rx` / `prepare_len`: עיגון האורך והמקטע הכתב לפני קליטה.

`LocalSlabPool::new(prealloc)` מקצה מראש arena, `take` לוקח דף ברירת מחדל, `take_for(cap)` לוקח את הדף הקטן ביותר שמכיל `cap`, `SlabPage` מוחזר מיד לבריכה עם `Drop`, `trim_idle_rss` מחזיר דפים פיזיים למערכת בזמן חוסר פעילות.

### נושאי UDP ו־TCP

`HioUdpLink` מגלף socket UDP מותאם, מיישם `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: socket יחיד או בריכת פורטים סדירה.
- `bind_reuse_port`: שיתוף פורט אחד בין עובדים רב־ליבה, עם חלוקת זרמים דרך הליבה.
- בחיוון נבדקים GSO ו־`UDP_GRO` ב־Linux; `with_mtu` דורש את ה־MTU של הנתיב המודע.
- `set_ttl` קובע TTL ל־IPv4 או ספירת קפיצות ל־IPv6, `set_ecn` מתג את סימון ECN היוצא.

`TcpLink` מספקת זרם אמינו עם פריימינג `[u16_be אורך | מטען]`, מצהירה על `LinkCaps::RELIABLE_STREAM` ותומכת בפריימינג שליחה-קבלה באמצעות כותרת שמורה של 2 בתים ומאגר הסתאגות `BytesMut` ללא העתקה (zero-copy) (נוסף, `recv_frame_bytes_mut` מאפשרת חיתוך ישיר של פריים `BytesMut` שניתן לשלוט בו). `connect` יוצר קישור, `connect_reuse` ו-`sim_open_reuse` תומכים ב-simultaneous open של TCP, ו-`TcpListener::bind` ו-`accept` מקבלים חיבורים. `TcpError` ו-`TcpResult` מאגדים שגיאות.

### `HioMpConn` ו־`HioMpListener`

`HioMpConn` הוא מטען חיבור לסשן יחיד; ה־reactor התחתון ממשיך לפעול עד לסגירה:

- `connect(link_li, peer_addr_li, cfg)`: קליטת קו בצד הלקוח, נתיבים נוצרים בזוגות לפי `(link, peer_addr)`.
- `listen(link_li, cfg)`: צד השרת מקים סשן על קישור קשור.
- `from_punched(role, path_li, cfg)`: שימוש ישיר ב־`PunchedPath` שהושג בחפירה, תוך שמירה על תאום אחד־ל־אחד בין מקומי לרחוק.
- `handle()`: קבלת `&MpShardHandle` לעובד בין־ליבות.
- `local_addr_li()`: כתובת הקישור של הקישור התחתון.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: הוספת נתיב חמה לסשן פעיל.
- `path_delivered_li()` / `path_rx_byte_li()`: סך בתים acked / RX לכל נתיב.
- `telemetry()`: מטען קריאת telemetry ללא אחזקה.
- `into_handle()`: צריכת המטען, לקיחת `MpShardHandle` להעברה בין חוטים.

`HioMpListener::plan(addr, port_cnt, cfg)` רשמת תוכנית קישור בלבד; ב־`accept` נקשרים הפורטים בתוך רנטיים hio ומוחזר `HioMpConn<HioUdpLink>` צד שרת; `plan_addr_li` מאפשר חזרה לשימוש בכתובת מוגדרת.

### מטען סשן משותף `MpSessionHandle`

`HioMpConn` ו־`MuxSessionHandle` שותפים את `MpSessionHandle` דרך `Deref`; שיטות זרם, דאטגרם, מנהל יד וסטטיסטיקה ממומשות פעם אחת בלבד:

- `open_stream` / `send` / `recv`: זרם אמין.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: דאטגרם לא־אמין.
- `close`: סגירה רכה.
- `wait_established` / `is_established`: המתנה או בדיקת השלמת מנהל יד.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: סטטיסטיקה ותמונת מצב נתיבים.
- `handle()`: קבלת `MpShardHandle`.

### `MpShardHandle`

מטען גבולי בין קרוטינים בין־ליבתיים ל־reactor, תומך ב־`send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, קליטה ושליחת דאטגרם ו־`close`. הוא מונע את הוצאת מצב הסשן `Rc<RefCell<_>>` מחוט ה־reactor.

### `HioMpMux` ו־`MuxSessionHandle`

`HioMpMux` שותף פורט UDP משותף ופורט תקשור TCP אחד לפי מזהה סשן מעורפל:

- `new(udp_li, tcp_listener_li)`: הקמת ריבוי־ערוצים חוט־יחיד.
- `register(key, cfg)`: הרשמת סשן באמצעות `ObfsKey`, מוחזר `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: הצמדת נושא גלישה או גיבוי לסשן קיים.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: שאילתות מישור ניהול.
- `send_punch`: שליחת חבילת חפירה מעורפלת מ־socket ה־UDP המשותף.
- `dial_mux_tcp`: קליטת קו לפורט תקשור TCP המשותף של הצד השני והשלמת אימות.

`MuxSessionHandle` הוא מטען סשן יחיד רשום בתוך `HioMpMux`:

- `session_id()`: מספר הסשן הרשום.
- `path_cnt()`: מספר הנתיבים הנוכחיים הרשומים דרך ה־Mux.
- שיטות זרם, דאטגרם, מנהל יד וסטטיסטיקה נותרות משותפות דרך `Deref` ל־`MpSessionHandle`.

`mux_driver_cfg`, `mux_runtime_builder` ו־`tcp_rx_cap` מספקים הגדרות מומלצות לצד שרת.

### מיזם החפירה

`HioPunchHost` מיישם את `PunchHost` של [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), מספק קישור UDP, בריכת פורטים, פתיחת TCP סימולטנית, שינה ושריון, ומאפשר לאסטרטגיות חפירה לרוץ ישירות על sockets אמיתיים.

`ObfsPunchHost::new(key, dir_client)` מעטף עליו שכבת [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) נוספת, כך שכל אסטרטגיית חפירה פועלת בשקיפות על נתיב מעורפל; `new_aead256` משתמש במפתח AES-256-GCM כיווני.

### crates קשורים

- [hio](https://atomgit.com/net3/hio): רנטיים אסינכרוני non-blocking בסיסי ו־sockets.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): מתחם מצב של פרוטוקול רב־נתיב.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): מופשט קישורים ו־trait של מרפדים.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): עיבוי ואריזת AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): אסטרטגיות חפירה ותיאום.

## פרטי הערכת ביצועים

${ ./bench/detail.md }
