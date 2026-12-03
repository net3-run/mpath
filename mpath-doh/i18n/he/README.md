# פירוק DoH רקורסיבי רב־מקור

`mpath-doh` מבוסס על זמן־ריצה אסינכרוני חד־ליבה של [hio](https://atomgit.com/net3/hio) ומגשם פירור DoH לפי RFC 8484. כבר בהתחלה מובנות כתובות bootstrap של nodes מוצפנות – מקומיות (Alibaba, Tencent, 360) ובינלאומיות (Cloudflare, Google, Quad9) – כך שפירוקים מתבצעים במקביל ובתחרות, ללא צורך ב־DNS כיתובי.

הגנה פנימית באמצעות תזמון hedging אדפטיבי, cache מוגבל טווח TTL ומסנן זיהום, להבטחת זמינות וזמני תגובה. לאורך כל השרשרת – ללא `Arc`, ללא locks וללא opreציות אטומיות.

## שימוש וממשקים

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // יצירת פירור רב־מקור עם תחרות מקבילית; מובנים IPs סטטיים של nodes DoH מקומיות ובינלאומיות
    let resolver = DohResolver::new(DohCfg::default());
    // פירוק מקביל של רשומות AAAA ו־A, עם סינון אוטומטי של כתובות מזוהמות או לא־ציבוריות
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### יצירת הפירור

`DohResolver::new` יוצר פירור thread-local על בסיס `DohCfg`. לכל upstream מוקצת whitelist נפרד של כתובות bootstrap; כברירת מחדל עדיפות לנודים המקומיים, והחלוקה מתבצעת לפי קבוצות רב־ענפה.

### אמצעי פירוק

`resolve_a`, `resolve_aaaa`, `resolve_txt` ו־`resolve_dual` – כולם מבצעים פירוק במנגנון hedging מקביל. בהיגד `NxDomain` נשמרת משמעות התשובה השלילית המוסמכת; `resolve_dual` שולח שאלות AAAA ו־A במקביל, ומקצר את הזמן הראשוני להקמת חיבור dual-stack.

### סינון תשובות

`is_sane_dns_ip` בודק אם כתובות בתשובה שייכות לטווחים ציבוריים רותים ברמה העולמית, ומחסום טווחים פרטיים, CGNAT (`100.64.0.0/10`), Fake-IP, Teredo ו־IPs של black hole נפוץ בהתקפות זיהום DNS.
