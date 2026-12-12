# גילוי כתובות ציבוריות דו-סטאק וטופולוגיית רשת

`mpath-pubip` מספק גילוי אסינכרוני של כתובות ציבוריות IPv4 / IPv6 דו-סטאק ל-NAT traversal רב-מסלולי, סיווג התנהגות STUN ממקורות מרובים, אתחול קר של BitTorrent IPv6 Mainline DHT ושמיעה למעבר מחדש לאחר ניתוק בין-פלטפורמות.

הוא מפריד בין כתובות הציבוריות של ממשקי הרשת הפיזיים, הכתובות הווירטואליות של רשת הכיסוי והכתובות הפרטיות ברשת המקומית: גילוי הכתובות הציבוריות מתבצע באמצעות הצבעת קונסנסוס של רוב מוסכם על ידי ספקים מ-ASNs שונים, כדי למנוע זיוף על ידי צומת יחיד; רשת הכיסוי מזהה אוטומטית Tailscale / WireGuard / ZeroTier ומשבטת את `docker`, `clash` ואת `198.18.0.0/15`.

## שימוש וממשקים

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // הפעלת שירות רקע לשמיעת שינויים בכתובות ציבוריות וברשת המערכת
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // המתנה להשגת קונסנסוס רוב מוסכם בסיבוב הגילוי הראשון של STUN דו-סטאק ו-BT DHT
    let snap = svc.wait_ready(Duration::from_secs(3)).await?;
    println!(
      "v4={:?} ({:?}) v6={:?} ({:?})",
      snap.v4, snap.nat_v4, snap.v6, snap.nat_v6
    );
    clear_default();
    OK
  })
}
```

### `PubIpService`

שירות גילוי דו-סטאק ושמירה על חיבור הפועל במעגל האירועים של `hio`:

- גילוי מקביל לכל סטאק – IPv4 ו-IPv6 – כך שחוסר זמינות של סטאק אחד אינו חוסם את האחר;
- מנוע גישור מבוסס EWMA RTT וקירור מעריכי, עם הצבעה קבוצתית לפי ספק (`ConsensusTally`);
- שילוב `PlatformNetMonitor` (ב-Linux באמצעות `AF_NETLINK`, ב-macOS באמצעות `PF_ROUTE`, ופיתרון גיבוי של סריקה מחזורית בין-פלטפורמות); שינוי בממשק או בנתב מגביר רענון לאחר חלון יציבות.

### `DhtProber` ואתחול קר של מראות

באמצעות [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) מבוצכת תחילה שאילתת רשומות AAAA של צ

### קריאת צילומי מצב והעתקה בין ליבות

`current` מספקת קריאה לצילום המצב העדכני, באופן מקומי-לכל-סיב וללא הקצאה.

`replica_channel()` יוצרת ערוץ SPSC; `add_replica_tx(tx)` מחברת את צד השליחה לשירות ודוחפת מיד עותק של הצילום הנוכחי. `spawn_replica_listener(rx)` מפעילה מאזין מראה בליבת עבודה ומאפשרת משותפות נקודות קצה ציבוריות ללא תלות במנעול הדדי או במשתנה אטומי.

`trigger_refresh()` מבקשת מהמערכת האחורית להריץ בדיקה מיידית.

## מתגי תכונות

ברירת המחדל אינה מפעילה תלויות כבדות, ולכן `bbb` ו-`msync` המרכזי נשארים ללא נפח TLS:

- `doh`: פירוש DoH לפי RFC 8484, מביאה את [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) ואת סטק ה-TLS/הבקשות של `hio`;
- `dht`: קידוד ופירוש DHT Mainline של BitTorrent, בשילוב עם `doh` מאפשר בדיקה מקוונת;
- `mirror`: אתחול קר של מראה DHT עבור IPv6, כולל במשתמע גם `doh` וגם `dht`;
- `netmon`: האזנה מקורית לאירועי רשת דרך `AF_NETLINK` ב-Linux / `PF_ROUTE` ב-macOS; כאשר לא מופעל, חוזרים לסריקה תקופתית;
- `full`: את כל האמור לעיל.

החזרת STUN, סריקת כרטיסי רשת מקומיים, הצבעת קונסנס וסוגי התצורה זמינים תמיד.
