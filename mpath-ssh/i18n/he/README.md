# העברת משטח השליטה מרחוק

`mpath-ssh` מיישמת ישירות את ערימת פרוטוקול SSHv2 על פני סביבת הרצה אסינכרונית של `hio`, ללא תלות בתת-תהליך `ssh` חיצוני או ב-`tokio`. היא מאפשרת להריץ שרת בצד המרוחק ולהעביר אותות שליטה של [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl) דרך קלט ופלט סטנדרטיים.

תומכת בהחלפת מפתחות `curve25519-sha256`, בהצפנה מאומתתת `chacha20-poly1305@openssh.com`, `aes256-gcm@openssh.com` ו-`aes128-gcm@openssh.com`, בתצורת OpenSSH ובאימות מאחסן דרך `known_hosts`, וכן באימות באמצעות `ssh-agent`, קבצי מפתחות וסיסמה.

## שימוש וממשקים

```rust
//! הדגמת ניתוח יעד מרוחק, קריאת כללי תצורת OpenSSH, אסקייפ פקודה מרוחקת וייצור `SshTarget`.

use mpath_ssh::{
  HostKeyPolicy, RemoteSpec, SshAuthConfig, SshTarget, parse_remote_spec, parse_ssh_config,
  shell_quote,
};

fn main() -> aok::Result<()> {
  let spec = parse_remote_spec("deploy@edge.example.com:/data/assets");
  let RemoteSpec::Remote {
    user,
    host,
    port,
    path,
  } = spec
  else {
    return Err(aok::anyhow!("expected remote SSH spec"));
  };

  let config_txt = "\
Host edge.example.com
  HostName 203.0.113.10
  User ops
  Port 2222
  StrictHostKeyChecking accept-new
";
  let rule_li = parse_ssh_config(config_txt);
  let target = SshTarget::resolve_with_rules(
    &host,
    user.as_deref(),
    port,
    None,
    Some(HostKeyPolicy::AcceptNew),
    &rule_li,
  );
  assert_eq!(target.user, "deploy");
  assert_eq!(target.hostname, "203.0.113.10");
  assert_eq!(target.port, 2222);

  let _auth = SshAuthConfig::default();
  let remote_cmd = format!(
    "{} --server --dir {}",
    shell_quote("msync"),
    shell_quote(&path)
  );
  println!("target={} remote_cmd={}", target.hostname, remote_cmd);
  aok::OK
}
```

### ניתוח יעד מרוחק

`parse_remote_spec` מנתח צורות של `user@host:path`, `[ipv6]:path` ו-`ssh://`. `SshTarget` משלב את `~/.ssh/config` (כולל `ProxyJump` ו-`RequestTTY`) עם פרמטרי החפיפה מהשורת פקודה, כדי לייצר את יעד החיבור הסופי.

### לקוח SSH וערוץ ביצוע

`SshClient` מבצע את מילוי ההעברה (handshake) באמצעות זרם TCP אסינכרוני של `hio`, ותומך בקבצי מפתחות, ב-`ssh-agent` או באימות באמצעות סיסמה (פלט `Debug` של `SshAuthConfig` מסתיר באופן מלא את הפרטים; בעת השמדת המושב הוא מאפס את חומרי המפתחות של AEAD, `Poly1305` ו-`PadRng`).

`SshExecChannel` פותח ערוץ ביצוע מרוחק על גבי חיבור יחיד ומאפשר קריאה וכתיבה דו-כיוונית של הזרמים הסטנדרטיים לפי חלון בתים; תומך בקפיצות `ProxyJump` איטרטיביות רבות-פנים (עומק מרבי 8) ובחילוף מפתחות KEX יוזם מצד הלקוח, המופעל לפי מספר הבתים שהועברו או לפי משך זמן; במצב strict-KEX מאפס את המונה ומעורר משימות הממתינות. הפעלת תכונת `test-util` מאפשרת לייצא תחליף בדיקה חוזר ונשנה `MockSshServer`.

### ערוץ שליטה

- `SshControlChannel`: מקים `ControlChannel` על גבי `SshExecChannel` שכבר אותת, קורא את מסגרת הפתיחה `MPCTL1\n`, ומעביר הלוך ושוב הודעות שליטה של [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) המקודמות באורך; כאשר קובץ ניתן לביצוע חסר בצד המרוחק (קוד יציאה 127), מחזיר שגיאה עם הוראות התקנה.
- `StdioControlChannel`: מימוש בצד השרת, המבוסס על צינורות קלט ופלט סטנדרטיים לשליחה וקבלת הודעות שליטה של [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) עם קידומת אורך של 4 בתים במערכת גדולה-סוף.

### מדיניות מפתחות מאחסן

`HostKeyPolicy` שולטת בהתנהגות האימות של `~/.ssh/known_hosts`: `Strict` – התאמה מדויקת, `AcceptNew` – אמון בהפעלה הראשונה וכתיבה, `Insecure` – דילוג על אימות.
