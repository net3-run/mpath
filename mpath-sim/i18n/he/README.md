# מדמה רשתות דטרמיניסטיות ו-NAT

`mpath-sim` מאפשרת לפרוטוקולי ריבוי-מסלול לפעול במלואם בזיכרון: שעון וירטואלי מקדם אירועים מנותקים, שער NAT בן 9 מצבים קובע התאמות וסינונים, והקישורים מחילים לפי ההתצורה השהיות, אובדן חבילות וצמצום מהירות. אותם קוד יכול לסיים בתוך אלפיות שנייה תרחישי WAN באורך דקות, תוך שמירה על תוצאות הניתנות לשחזור.

היא אינה קשורה לכרטיסי רשת אמיתיים ואינה תלויה בזמן הרצה אסינכרוני; באמצעות `SimWorld` היא חושפת צמתים, שקעים, קישורים ומארחי פריצה, כדי שבדיקות יחידה ובדיקות רגרסיה יוכלו להפעיל אותה ישירות.

## שימוש וממשקים

```rust
//! הדגמת השלמת שלוש-הידור ומעבר זרם אחד ברשת וירטואלית דטרמיניסטית.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // זרע קבוע מבטיח שגם אובדן חבילות, תנודתיות ותזמון יהיו ניתנים לשחזור מלא
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // קישור שקע וירטואלי והשגת הכתובת הציבורית של השרת
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // קידום זמן וירטואלי ב-2 ms בכל צעד, עד שהשתיים מצדדים משלימים שלוש-הידור
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // שליחת זרם וקריאתו בצד הנגדי, וסיום עם FIN
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("בזמן הווירטואלי {:?} התקבלו {} בתים", world.elapsed(), got.len());
  Ok(())
}
```

הקוד המלא מופיע ב־[examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` יוצר ידית עולם הניתנת לשכפול; אותו זרע ואותו סדר פעולות יניבו את אותן תוצאות.

- `add_node` / `add_node_with_nat`: מוסיפים צומת והתנהגות NAT, ומחזירים את מזהה הצומת.
- `bind_socket` / `bind_socket_with_mtu`: מקשרים בצומת שקע UDP או TCP וירטואלי.
- `node_pub_addr`: מקבלים את הכתובת הציבורית של הצומת לאחר ההתאמה ב-NAT.
- `set_node_profile` / `set_socket_profile`: מחליפים את פרמטרי הקישור.
- `set_blackout` / `set_socket_blackout`: מדמים ניתוק קישור.
- `rebind_nat`: גורמים לצומת להחליף כתובת IP ציבורית, כדי לכסות תרחישי נדידה.
- `node_stat`: קוראים את הספירות המצטברות של שליחה וקבלה, אובדן חבילות ו-ECN.
- `now` / `elapsed` / `advance_by` / `step`: מקדמים את הזמן הווירטואלי.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: תפיסת חבילות ומעקב אחר ראשי חבילות.

### `LinkProfile`

מתאר את המאפיינים הפיזיים והתפעוליים של קישור חד-כיווני; הערכים המוגדרים מראש מייצגים קישור נקי בהשהיה של 20 ms:

- `prop_delay`, `jitter`: השהיית התפשטות ותנודתיות אחידה.
- `bw_bps`, `queue_byte_cap`: רוחב הפס של צוואר הבקבוק ב-DropTail והמגבלה העליונה של התור.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: דלי חוליות בשיעור אחד או שניים, המסוגלים לאבד חבילות או לסמן ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: אובדן חבילות בלתי תלוי ואובדן חבילות גושתי לפי מודל Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: אי-סדר ושיאי השהיה בעלי זנב כבד.
- `ack_compress_span`: מיזוג ACKs קטנים.
- `blackout`, `block_udp`, `mtu`: ניתוק קישור, חסימת UDP בלבד ובור שחור של MTU במסלול.
- `codel_target`, `codel_interval`, `codel_ecn`: ניהול תורים פעיל באמצעות CoDel.
- `tcp_rto`: זמן ההמתנה לחידוש שידור לאחר אובדן מקטע ב-TCP אמין.

`SimLinkStat` מסכם את מספר הבתים והחבילות שנשלחו ונתקבלו בכל כיוון, וכן את סיבות אובדן החבילות — אקראי, תור, דלי חוליות, NAT, MTU, CoDel ובור שחור — ואת סימוני ECN ומספר חידושי ה-TCP.

### `SimNat`

`SimNat` הוא שער מצב אמיתי המנתב לפי `NatType`: עבור NAT קוני הוא מתחזק התאמות בלתי תלויות בנקודות קצה, ועבור NAT סימטרי הוא מקצה פורטים לפי קבוצת היעד; בנוסף הוא מיישם סינון נכנס בלתי תלוי בנקודות קצה, תלוי-כתובת ותלוי-פורט. `with_port_range` יכולה לצמצם או להרחיב את מרחב הפורטים המותאמים, כדי ליצור תרחישי סימטריות מחמירים.

### הפעלת מפגשים

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: מקדמת את השליחה, הקבלה והטיימרים של זוג מפגשים.
- `drive_flow_li(world, flow_li, step)`: מקדמת בו-זמנית קבוצות רבות של `SimFlow`, המשתפות אותו צומת צוואר בקבוק.
- `run_pair(world, future_a, future_b, max_sim_dur)`: מקיימת ויפוי מקביל של שני future בזמן הווירטואלי, מתאים לתהליכים אסינכרוניים כגון פריצת חסמים.

### פריצת חסמים וזרזור

`world.host(node_id)` מחזיר `SimPunchHost`, המיישם את `mpath_punch::PunchHost` ומאפשר לאסטרטגיות אמיתיות לפריצת חסמים לפעול על צומת מדומה. `SimControlPair::new(world, ep_a, ep_b, one_way)` יוצר זוג ערוצי בקרה עם השהיית התפשטות, ומיישם גם `ControlChannel` וגם `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` מוסיף לכל קישור ראש `ChannelData` בן 4 בתים, ומרבה את תעבורת הזרזור לפי ערוץ; `RelayQueue::push_drop_oldest` ו-`PushOutcome` מספקים תור בעל גבול ומדיניות זריקה, ואילו `ChannelDataHdr` אחראי לקידוד ופירוק הראש.

### תפיסת חבילות ומעקב

`PcapWriter` יכולה לכתוב לפורמט libpcap, כדי לאפשר בדיקה באמצעות Wireshark; `SimPacketTrace` רושם לכל חבילה שנשלחה את הצומת, סוג החבילה, המספר הסידורי והאורך, לצורך אימות עלויות ושיעור FEC.

### חבילות קשורות

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：הסשן ה-sans-I/O הנבדק.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：הפשטות קישור וזיכרון מעבר.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：הגדרות סוגי NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：הפעלת אסטרטגיית פריצת דרכים במארח מדומה.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：מימוש הסשן בסביבת ריצה אמיתית.
