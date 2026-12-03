# פירוק חור דו־עשתי ובוטסטראַפ רב־מסלולי

`mpath-boot` מפריד את תהליך הקמת ההתחברות של אפליקציות רב־מסלוליות לשכבת בוטסטראַפ עצמאית: שינוי STUN, פירוק חור בו־זמני בארבעת ערוצי האינטרנט הציבורי, רשת overlay והרשת הפנימית, מרוץ UDP, פתיחת TCP בו־זמני וניוד במעבר פרטים בעת ניתוק, לשימוש משותף ב־[msync](https://atomgit.com/net3/mpath/tree/main/msync) ו־[bbb](https://atomgit.com/net3/mpath/tree/main/bbb).

בסיס הליבה שואב מ־[mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) ו־[mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs).

הלקוח מתגלגל במקביל לפי RFC 8305: 200 ms לאחר תחילת פירוק החור ב־UDP, מתבצע חיבור בו־זמני לכל מועמדי ה־TCP, והמצליח הראשון מנצח; כאשר ה־UDP חסום אין המתנה למלוא חלון הפירוק. הפרופיל של המועמדים סורק תחילה את הממשקים המקומיים; בהיעדר IPv6 ציבורי או ULA, נדלגים על STUN ב־v6.

## שימוש ומשקפי

```rust
//! הדגמת בניית תצוגת פרטים משותף, פרופיל מועמדים דו־עשתי ונושא מידע בהודעה/מעורבל.

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // סיכום ארבעת ערוצי ה־UDP המשותפים ופרטי האזנה של TCP
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // בניית פרופיל מועמדי פירוק חור לפי ה־IP הנראה של הצד השני, והוצאת רשימות כתובות UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // נושא מידע בהודעה או מעורבל ללא הגדרה, לבחירה בהקמת חיבור עתידית
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### נושאי שילוח

- `PlainCarrier`: שימוש ישיר בהעברת UDP/TCP בהודעה של `HioLink`.
- `ObfsCarrier`: מריצת `ObfsLink` על כל מסלול־משנה של UDP/TCP, תואם לפירוק שימוש משותף.
- `AeadCarrier`: נושא כיווני AES-256-GCM; שתי תוכניות המפתחות מתרחבות פעם אחת בלבד ומשותפות באמצעות `Rc` לכל סוקטי הפירוק.

### בריכת פרטים ופרופיל מועמדים

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: קישור ערוצים מקבילים v4/v6 ברשת הציבורית וב־overlay, והשלמת שינוי STUN.
- `SharedBootPool`: מטפס מפות STUN של השדון, תצוגת כרטיסי הרשת המקומיים ופרטי האזנה; `fetch_refresh` / `apply_refresh` תומכים רענון חלקי ברקע ללא נעיל.
- מיפוי פרטי שער: בעת הפעלה סורקים את השער המוגדר, פוגשים בקשות UDP/TCP לפי RFC 6886 NAT-PMP / RFC 6887 PCP, מחדשים ברקע לפי תקופת ההשאלה ומשחררים בעת הפירוק. כל בקשה נושאת זמן המתנה קצר; בהיעדר שער או בסביבת CI אין חסימת הבוטסטראַפ.

### הקמת חיבור, שימוש חוזר וניוד

- `boot_client_p2p` / `boot_server_p2p`: הקמת חיבור דו־עשתי נקודה־ל־נקודה לשביל בודד וערבול חם של פירוק חור ברקע.
- `boot_mux_client` / `mux_daemon_spray`: הקמת חיבורים מעורבלים רב־שביליים על פרט שדון משותף, שפיות משותפת בתחתית NAT סימטרי ופתיחת TCP בו־זמני (`obfs_tcp_sim_open`).
- `roam_obfs_udp`: לאחר מעבר רשת, סריקה ב־UDP חדש והעברת שביל רב־מסלולי קיים.
