# סנכרון אינקרמנטלי של קבצים באמצעות מסלולים מרובים

`msync` היא כלי שורת פקודה לסנכרון אינקרמנטלי, המיועד לזמני השהיה גבוהים, לאובדן חבילות אקראי ולשיתוף ספריות בין רשתות. ניתן להשתמש בה גם כספרייה משובצת.

הכלי מקים ערוץ בקרה באמצעות [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) ומפעיל אוטומטית את צד הקליטה במערכת המרוחקת. לאחר מכן הוא מבצע העברה מקבילית דרך ארבעה ערוצים על גבי רשת ציבורית דו-סטאקית ורשת כיסוי; אם פתיחת המנהורים נכשלת, הוא חוזר לריכוז TCP רב-ערוצי באמצעות [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ומשתמש ב-DPLPMTUD לחקר MTU של המסלול באופן אדפטיבי.

מישור הנתונים משתמש ב-FastCDC לפיצול תוכן, בהשוואת סיכומי טווח, בדחיפה אינקרמנטלית ישירה ללא RTT ו בזרם מסגרות `Bytes` ללא העתקה; הוא מעביר נתונים בדחיפה שקופה של `zstd` ומתאים את עצמו למהירות הקו בפועל. אינדקס הספריות מבוסס על טבלה ממוינת שטוחה ועל סיכום קידומת; פיצול קבצים גדולים, חשיש שורש של BLAKE3 וסיכומי הפיצולים מבוצעים כולם במעבר קריאה יחיד על הדיסק.

## השוואת ביצועים

${ ./bench/overview.md }

## התקנה

יש להתקין את `msync` הן בלקוח הן בצד הקליטה המרוחק. אם המערכת המרוחקת אינה מותקנת, שורת הפקודה תחזיר קוד יציאה `127` והודעת התקנה:

```bash
cargo install msync
```

בעת שילוב כספרייה לסנכרון אינקרמנטלי אסינכרוני בלבד, ניתן להשבית את תכונת ה-`cli` המוגדרת כברירת מחדל בקובץ `Cargo.toml` באמצעות `default-features = false`.

## שימוש

תחביר הפרמטרים המיקומיים זהה לזה של כליי סנכרון ספריות נפוצים. לאחר יצירת ערוץ הבקרה באמצעות SSH בפעם הראשונה, פתיחת המנהורים וההעברה המקבילית מתבצעות אוטומטית:

```bash
# דחיפת ספרייה מקומית למערכת מרוחקת
msync -avz ./src user@host:/srv/assets

# הצגת תוכנית האינקרמנט בלבד וסינון יומנים וקבצים זמניים
msync -avPn --exclude '*.log' --exclude '*.tmp' ./src user@host:/srv/assets

# משיכה מהמערכת המרוחקת לספרייה המקומית
msync -avz user@host:/srv/assets ./dst
```

במצב חיבור ישיר, הצד המרוחק מאזין במספר פורטי UDP. הלקוח זקוק רק לכתובת כניסה אחת, ובשלב ההנחת היד (Handshake) הפורטים הנוספים נפתחים אוטומטית:

```bash
# האזנה במערכת המרוחקת; :0 גורם למערכת להקצות פורט ולשמור אותו קבוע לאורך הפגישות
msync serve /srv/assets --listen 0.0.0.0:60000 --secret demo-secret
msync serve /srv/assets --listen 0.0.0.0:0 --secret demo-secret --once

# דחיפה, משיכה או סנכרון דו-כיווני
msync push ./src 203.0.113.10:60000 --secret demo-secret
msync pull 203.0.113.10:60000 ./dst --secret demo-secret
msync sync ./dir 203.0.113.10:60000 --secret demo-secret

# זיהוי סוג ה-NAT המקומי וכתובות מועמדות לדו-סטאק/רשת כיסוי
msync probe
msync probe --json
```

### ספרייה משובצת

```rust
//! הדגמה של ביצוע סנכרון משיכה מקומי (loopback) באמצעות `StandaloneSecretAuth`, `bind_listener`, `serve_conn` ו-`run_pull` בתוך ממשק ריצה חד-שרתי של `hio`.

use std::{
  env::temp_dir,
  fs,
  net::SocketAddr,
  path::PathBuf,
  process,
  time::{SystemTime, UNIX_EPOCH},
};

use hio::{Runtime, spawn_local};
use msync::{SeedPolicy, StandaloneSecretAuth, SyncConfig, bind_listener, run_pull, serve_conn};

fn make_temp_dir(tag: &str) -> aok::Result<PathBuf> {
  let nanos = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_or(0, |d| d.as_nanos());
  let path = temp_dir().join(format!("msync-example-{tag}-{}-{nanos}", process::id()));
  fs::create_dir_all(&path)?;
  Ok(path)
}

fn main() -> aok::Result<()> {
  let srv_dir = make_temp_dir("srv")?;
  let cli_dir = make_temp_dir("cli")?;
  fs::write(srv_dir.join("hello.txt"), b"msync standalone sync\n")?;

  let mut srv_cfg = SyncConfig::new(srv_dir.clone());
  srv_cfg.pin_cpu = false;
  srv_cfg.seed_policy = SeedPolicy::Public;
  let srv_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"server-node");

  let mut cli_cfg = SyncConfig::new(cli_dir.clone());
  cli_cfg.pin_cpu = false;
  let cli_auth = StandaloneSecretAuth::with_node_seed(b"demo-secret", b"client-node");

  let cli_dir_chk = cli_dir.clone();
  Runtime::new()?.block_on(async move {
    let listen: SocketAddr = "127.0.0.1:0".parse()?;
    let listener = bind_listener(listen, &srv_cfg).await?;
    let peer_addr_li = listener.local_addr_li();

    let srv_task = spawn_local(async move { serve_conn(listener, srv_cfg, srv_auth).await });
    let cli_stats = run_pull(peer_addr_li, cli_cfg, cli_auth).await?;
    let _srv_stats = srv_task
      .await
      .map_err(|_| aok::anyhow!("server task panicked"))??;

    let synced = fs::read_to_string(cli_dir_chk.join("hello.txt"))?;
    assert_eq!(synced, "msync standalone sync\n");
    println!(
      "synced {} bytes over {} ports",
      cli_stats.logical_bytes, cli_stats.ports_used
    );
    aok::OK
  })?;

  let _ = fs::remove_dir_all(srv_dir);
  let _ = fs::remove_dir_all(cli_dir);
  Ok(())
}
```

## אבטחה

במצבי UDP/TCP ישירים חובה לספק מפתח משותף (`--secret` או `--secret-file`); בהיעדרו הכלי מדווח שגיאה ויוצא ללא חזרה לערך ברירת המחדל המובנה. רק לבדיקות מקומיות ניתן להשתמש ב-`--insecure-dev-secret`. אם קריאה לספרייה אינה מגדירה את `SyncConfig::session_key`, תופעל התראה והמפתח הפתוח לפיתוח ישמש; בסביבות ייצור חובה להעביר מפתח במפורש.

מישור הנתונים מפיק הצפנה כיוונית של AES-256-GCM מהמפתח-סשן, עם אימות לכל חבילה והגנה מפני שידור חוזר. מסגרות בקרה ששונו או זויפו נדחות כבר בשלב הפענוח. המפתחות מוסתרים בתצוגת `Debug` ומאופסים בעת שחרור.

ניתוח נתיבי הכתיבה לדיסק מאושר לאמצעות מתאר הקובץ של ספריית השורש המסונכרנת: ב-Linux מועדפת `openat2(RESOLVE_BENEETH | RESOLVE_NO_SYMLINKS)`; במערכות Unix אחרות נבדק כל שלב באמצעות `O_NOFOLLOW` כדי למנוע הימלטות דרך קישורים סימבוליים. עדיין קיים חלון מקבילי בין האימות לפתיחה המאוחרת יותר לפי הנתיב. כדי לחסל לחלוטין בעיית TOCTOU יש להפוך את כל פעולות הקריאה והכתיבה לדיסק לפעולות יחסיות ל-fd; מדובר במשימת שיפור עתידית.

## מטמון מצב

הספרייה `.msync/` שבשורש שומרת את אינדקס החלקים ואת קו הבסיס לסנכרון, כדי לדלג על קבצים שלא השתנו. לקובץ המצב מצורף סוף בדיקה של 16 בתים; לאחר כתיבה נשלם לכונן וספריית האב מתרעננת; מטמון שהותקן עקב הפסקת חשמל או קיצוץ ייזרק בעת הטעימה וייבנה מחדש כסנכרון ראשוני.

באותה ספרייה מותרת יחידת כתיבה אחת בכל רגע: `.msync/state.lock` נלכד על ידי `File::try_lock`, והכותב השני מקבל שגיאה מידית. מצב סימולציה אינו יוצר ספרייה זו.

## פרמטרים

### פרמטרים כלליים

- `-a`, `--archive`: הגדרת ברירת מחדל לסנכרון ארכיון; סימן מצב תאימות, מאפשרת סריקה רקורסיבית של ספריות.
- `-r`, `--recursive`: סריקה רקורסיבית של ספריות (פעיל כברירת מחדל).
- `-z`: הפעלת הגדרת דחיסת העברה של `zstd`.
- `-v`, `--verbose`: הצגת פרטי סטטיסטיקות ההעברה.
- `-q`, `--quiet`: דיכוי פלט שאינו שגיאה.
- `-P`, `--progress`: הצגת נתוני טלמטריה של התקדמות ההעברה.
- `-n`, `--dry-run`: סימולציה של תוכנית הסנכרון, ללא כתיבה או מחיקת קבצים בדיסק.
- `--stall-timeout <SECS>`: הפסקה אם לא התקבלו בתים חדשים או שהכתיבה לדיסק נדחתה מעבר למספר השניות שצוין (ברירת מחדל `60`, `0` מנטרל).
- `--exclude <PATTERN>`: החרגת נתיבים לפי תבנית ווילדקארד, ניתן לשימוש חוזר.
- `--subdir <PATH>`: הגבלת יקף הסנכרון לספריית משנה יחסית.
- `--no-gitignore`: אי קריאת `.gitignore`.
- `--ignore-file <PATH>`: ציון קובץ כללי התעלמות מותאם אישית.
- `--delete`: סנכרון פעולות מחיקה לצד השני.
- `--conflict <POLICY>`: מדיניות הכרעה בסתירות, אפשרויות: `newest` (ברירת מחדל) או `keep-both`.
- `--watch`: מאזין באופן רציף לשינויים במערכת הקבצים ומבצע סנכרון תוכם.

### העברה וחיבור

- `-p`, `--ssh-port <PORT>`: מכסה את מספר הפורט לחיבור ה-SSH.
- `-i`, `--identity <KEY_PATH>`: מציין מפתח פרטי ל-SSH; ניתן לציין אותו כמה פעמים.
- `--remote-bin <BIN>`: נתיב ה-`msync` שיופעל בצד הרחוק; ברירת המחדל: `msync`.
- `--strict-host-key <POLICY>`: מדיניות מפתח המארח ל-SSH; אפשרויות: `accept-new` (ברירת מחדל), `strict`, `insecure`.
- `--tcp-only`: מדלג על ניקוב UDP ומפעיל, באמצעות תיווך SSH, איחוד רב-נתיבי של TCP דרך [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio).
- `--ports <N>`: מספר פורטי ה-UDP המקביליים לאיחוד; טווח `1..=8`; ברירת מחדל `4`.
- `--tcp-conns <N>`: מספר חיבורי ה-TCP המקביליים במצב חזרה ל-TCP או עם `--tcp-only`; טווח `1..=6`; ברירת מחדל `3`; כולם משתמשים בפורט האזנה אקראי אחד.
- `--workers <N>`: מספר חוטי החישוב; `0` = הקצאה אוטומטית.
- `--no-pin`: מכביר את קישור ליבות ה-CPU.
- `--cc <MODE>`: מצב בקרת צפיפות, אפשרויות: `highspeed` (ברירת מחדל), `smooth`, `balanced`.
- `--compress <LEVEL>`: רמת `zstd`, אפשרויות: `auto` (ברירת מחדל), `off`, `ultrafast`, `superfast`, `fastest`, `fast`, `balanced`, `strong`, `high`.

### אימות ופלט

- `--secret <TEXT>`: המפתח המשותף למצב חיבור ישיר.
- `--secret-ro`: אימות בהרשאות קריאה בלבד.
- `--secret-file <PATH>`: קריאת המפתח המשותף מקובץ.
- `--insecure-dev-secret`: התרת מפתח פיתוח מובנה, לטובת בדיקות מקומיות בלבד.
- `--json`: פליטת נתוני טלמטריה בתעבורה בפורמט JSON.
- `-V`, `--version`: הצגת מידע על הגרסה.

### פקודות משנה

- `serve <DIR> --listen <IP:PORT> --once --max-sessions <N>`: האזנה לספרייה; `--once` שקול ל-`--max-sessions 1`.
- `push <SRC> <PEER> [REMOTE_SUBDIR]`: דחיפת ספרייה או קובץ יחיד.
- `pull <PEER> <DST> [REMOTE_SUBDIR]`: משיכה לספרייה מקומית.
- `sync <LOCAL_DIR> <PEER>`: סנכרון דו-כיווני.
- `probe`: פליטת פרופיל NAT וממשק של המכשיר המקומי, ניתן להשתמש יחד עם `--json`.

## פרטי הערכת ביצועים

${ ./bench/pairwise.md }

${ ./bench/local.md }

> מבחן זעיר של Criterion במכשיר יחיד (macOS arm64): עומס מעורב של 64 MiB במעבר יחיד של FastCDC + BLAKE3 — כ-966 MiB/s; הכנסת 100,000 רשומות למדד שטוח — כ-21.1 ms (4.7 מיליון רשומות/שנ').

${ ./bench/detail.md }
