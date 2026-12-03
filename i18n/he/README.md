# ארכיטקטורת התעברת רב־נתיבה רב־נשאת

`mpath` הוא סטוק פרוטוקול העברה רב־נתיבה עצמאי, המיועד לצמדים בין־פלטפורמיים בעלי השהיה גבוהה, אובדן חבילות גבוה ויכולת חישוב חלשה; משתמש בהנעה אסינכרונית מאוחדת (השלמה/כוננות) של `hio` ובבריכת בופרים ללא העתקה, ומפרק את הקמת קישור בקרה, חציבת NAT, שידור וקליטה רב־נשאת ושליטת צפיפות לפי זרימה – למשפחות crate מותקנות.

## גבולות מודול ותופולוגיית תלויות

```mermaid
flowchart TD
  App["יישומי רמה גבוהה או רשת וירטואלית"] --> Boot["mpath-boot (חציבת דו־סטאק ב־4 ערוצים, STUN, פתיחת TCP בו־זמנית ו־bootstrap רב־שימוש)"]
  Msync["msync (מנוע סנכרון זיגמטי רב־נתיבה ו־command line)"] --> Boot
  Bbb["bbb (צמדי רשת חלשה רב־נתיבה בין־פלטפורמי, ניבוי מקומי ו־חיבור מחדש ללא רגישות)"] --> Boot
  Bbb --> BbbTerm["bbb-term (מספרת VT ללא־מצב, סנכרון הפרשים ו־ניבוי מקומי)"]
  Boot --> Hio["mpath-hio (runtime ללא העתקה של hio, נשאי UDP/TCP ושכבת אסמבלה)"]
  Boot --> Obfs["mpath-obfs (טשטוש זרימה מבוסס ihash ו־הפרדת session ב־O(1))"]
  Boot --> Punch["mpath-punch (אסטרטגיית חציבת דו־סטאק, DualStackProfile ומתאם)"]
  Boot --> PubIp["mpath-pubip (זיהוי פומבי דו־סטאק, BT IPv6 DHT והקשש רשת)"]
  Boot --> Ssh["mpath-ssh (ערוץ בקרת SSHv2 נייבי של hio)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (פרס DoH רב־מקור ו־סינון נגד זיהום)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (מספרת מצב רב־נתיבה sans-I/O)"]
  Hio --> Ctl["mpath-ctl (תיקון בקרה ו־הודעה מאוחדת)"]
  Hio --> Punch
  Hio --> Link["mpath-link (כתובות קישור ו־AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion ו־enum סטטי רב־אסטרטגיות)"]

  Sim["mpath-sim (סימולציית רשת בדידית publish=false ו־relay רב־שימוש)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## קואורדינציית שכבת הבקרה ותהליך החציבה

`mpath-ctl` תלוי רק ב־`mpath-codec` וב־`thiserror`, אינו מצופף לסיווג NAT, לאסטרטגיית חציבה או למישוך נתונים. סוגי הודעות מובחנים דרך מעטפת הודעה מאוחדת `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` שמבודדת את מרחב הריאוטינג:

- `0x0000..=0x00FF`: יציאת session ומשא־ומתן מטא־מידע רב־נתיבה
- `0x0100..=0x01FF`: חילוף פרופילי יכולת חציבה והתאמה דו־צדדית נגד התנגשות
- `0x0200..=0x02FF`: סיגנלי חציבת Cone UDP רב־פורטים משותפת
- `0x0300..=0x03FF`: סיגנלי ניבוי פורטי NAT סימטרי וחציבת סריקת תדרים
- `0x0400..=0x04FF`: סיגנלי התאמת פתיחת TCP בו־זמנית
- `0x8000..=0xFFFF`: הרחבות בקרה מותאמות אישית ברמה העליונה

```mermaid
sequenceDiagram
  participant A as צמד A (mpath-hio / סימולציה)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as צמד B

  A->>Ctl: הקמת ערוץ בקרה (SSH stdio / relay / חיבור ישיר)
  Ctl-->>B: הקמת ערוץ בקרה דו־כיווני ואמין
  Note over A,B: נתיב גיבוי מוכן, ניתן לפתוח session ללא המתנה דרך RelayLink

  par שלב 1: חילוף פרופיל והחלטת תפקיד (0x0100)
    A->>B: PunchProfile (NatType, כתובות מועמדות, local_nonce)
    B->>A: PunchProfile (NatType, כתובות מועמדות, remote_nonce)
  end
  Note over A,B: כאשר שני הצדדים מפעילים חציבה בו־זמנית, שבר־התנגשות ללא־מצב לפי local_nonce > remote_nonce

  alt תנאי חיבור ישיר מתקיים
    Note over A,B: בחירת אסטרטגיה לפי מטריצת NAT בגודל 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate סיגנלים מתואמים ומתוזמנים
    B-->>A: PunchStrategy::respond מענה ו־קיטון socket מקומי
    A<-->B: ניסויים מקבילים באותו handle ואישור PunchPacket
    Note over A,B: העברת Vec<PunchedPath> ל־aggregation רב־נתיבה ב־mpath-core ללא החלפת fd
  else חסימת קיר סימטרי או נסיגה עקב פג זמן נתיב
    Note over A,B: מעבר למנגנון נסיגה והגנת רשימה שחורה, שמירה על ערוץ גיבוי RelayLink
  end
```

## תכנון אסינכרוני וללא העתקה

- העברת בעלות השלמה: `AsyncLink<B: OwnedBuf>` מחזיר את בעלות הבופר לאותו מסלול דרך `send_to(dst, buf)` ו־`recv_from(buf)`, בשילוב עם `SlabPage` ו־`LocalSlabPool` להשגת יציבות אפס־allocation; על Linux מופעל `UDP_SEGMENT` wholesale אוטומטית, ועל Windows ו־macOS פועל בצורה חלקה.
- הפרדת מישוך בקרה ממישוך נתונים: `ControlBootstrap` ו־`ControlChannel` אחראיים רק להקמת הודעה ראשונית והצתה מנותקת, מתאימים ל־SSH stdio, relay, העברות מותאמות או תיכון חיבור ישיר.
- חציבה סימטרית מותקנת: `PunchStrategy<B, H>` מאחד את הצד הפעיל `initiate` והצד הפסיבי `respond`; Cone, Sym (כולל EasyTier מערך 84/25 socket ו־spraying פורטי LCG בכל מחזור) ו־פתיחת TCP בו־זמנית – כולם משולבים ב־`mpath-punch`; `DualStackProfile` מתחרה בו־זמנית על 4 ערוצים עצמאיים: IPv4 ציבורי, IPv6 ציבורי, IPv4 רשת־כיסוי/פנימי (Tailscale / LAN) ו־IPv6 רשת־כיסוי; הערוץ הראשון שנצבר פותח session, והשאר מאוחדים דינמית באמצעות `HioMpPathAdder`; MTU נתיב מבחין בין משפחת IPv4 `1340->1472 B` לבין IPv6/רשת־כיסוי `1200->1452 B`, בשילוב הגנת `dont_frag_ok`, הגבלת עליון אפס־RTT דרך `EMSGSIZE` ו־זיהוי black-hole בזרימה מעורבת להורדה מחדש בסריקה לפי הצורך.
- רב־נתיבה אסינכרוני ללא חסימה ושליטת צפיפות לפי זרימה: כל נתיב חסום מתרוקן אסינכרונית על־ידי משימת TX נפרדת, ומנוטרל head-of-line blocking של נתיב איטי; `StreamClass` משדרג `Highspeed` (הפרדת gradient השהיה מ־dropping אקראי, trTCM rate-limit unlocking מתוזמנת) לזרימות Throughput גבוה ו־VOD, ומשדרג `Smooth` לזרימות סנכרון רקע, בשילוב ECF/BLEST heterogeneous RTT scheduling למניעת reordering blocking של רשת ציבורית ו־tunnel מהיר במסלול משותף; תת־נתיבי TCP המצהירים `RELIABLE_STREAM` דולגים על retransmission רמת־חבילה ו־congestion control משני.

## בחירת סימולציית רשת ומסגרת מובנית

השוואה בין פתרונות סימולציית רשת נפוצים ב־Rust:

| פתרון                    | מנגנון פעולה                                                          | רמת יישום                                 | התאמה ל־`hio` ולמספרת מצב העברה                                                                               |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | שעון וירטואלי דטרמיניסטי ו־queues משתלבים                             | UDP / QUIC protocol stack                 | גישה קרובה ביותר, אך אינו תומך באופן טבעי `AsyncLink<OwnedBuf>` ומטריצת NAT רב־נתיבה                          |
| `turmoil`                | חסימת `tokio::net` להזנת השהיה ואובדן                                 | שירותי distributed של Tokio               | קשור ל־`tokio`, אינו מתאים ל־sans-I/O ול־`hio`                                                                |
| `madsim`                 | החלפת runtime של Tokio והשתלטות על שעון ומקור מקרי                    | בדיקות דטרמיניסטיות ל־cluster של Tokio    | קישור חזק ל־`tokio`, מוסיף runtime coupling כבד                                                               |
| `Linkem`                 | `netns` Linux ו־`netem` kernel virtual NIC                            | בדיקות שחור־קופסה על בינארי אמיתי ב־Linux | תלוי root ב־Linux, אינו ניתן לשחזור מילי־שנתי מקומי על macOS                                                  |
| [mpath-sim](./mpath-sim) | שעון אירועים בדידי דטרמיניסטי, `LinkProfile` ו־NAT וירטואלי ב־9 מצבים | ליבת פרוטוקול, מנוע חציבה ו־runtime `hio` | אפס תלויות runtime חיצוניות, תומך בשחזור מילי־שנתי עד 10s לאובדן WAN, ISP token bucket rate limit ו־NAT punch |

חבילת הסימולציה מוגדרת ב־`Cargo.toml` עם `publish = false`; בעיות מתועדות ופתורות offline ב־[mpath-sim](./mpath-sim) לפני בדיקות רשת ציבורית מרובות־מכונות.

## רשימת מודולים

workspace כולל 17 חבילות גבוהה־תלות, עם אפס `Arc` / `Mutex` / atomic variables ו־gate סטטי מלא של `ihash`:

### ממשקי יסוד ו־layer פרוטוקול

- [mpath-codec](./mpath-codec): codec בינארי, מגדיר `Reader`, `Writer`, `Encode` ו־`Decode`.
- [mpath-link](./mpath-link): מודל כתובות קישור ו־ability bits ללא runtime coupling, מגדיר `AsyncLink<B: OwnedBuf>` אסינכרוני ללא העתקה.
- [mpath-ctl](./mpath-ctl): תיאוריה מותקנת של קישור בקרה וערוץ הודעות, מגדיר `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` ו־`ControlMsg` מסויג.
- [mpath-doh](./mpath-doh): פרסר DoH RFC 8484 רב־מקור מבוסס `hio`, עם whitelist של IPs ייזום פנימי/חיצוני, racing ו־סינון נגד זיהום.
- [mpath-nat](./mpath-nat): מודל `NatType` ב־9 מצבים, RFC 5389 STUN codec, `NatClassifier` ו־NAT-PMP (RFC 6886) / PCP (RFC 6887) stateless codec.
- [mpath-pubip](./mpath-pubip): זיהוי פומבי דו־סטאק IPv4 / IPv6, extraction של כתובות רשת־כיסוי (Tailscale/WireGuard) ב־nodes נפרדים, BT IPv6 Mainline DHT (BEP 32 / BEP 42) ו־cold start של university mirror, cross-platform disconnection event listening ו־cross-core SPSC cache.
- [mpath-obfs](./mpath-obfs): תומך ב־obfuscation header מהיר `ihash` (20 bytes) ו־AEAD single-pass hardware `AES-128/256-GCM` / `AEGIS-128L` (32 bytes), בשילוב `O(1)` session demultiplexing ו־anti-replay sliding window בגודל `2048` bits.

### שליטת צפיפות, ליבה, חציבה ו־runtime

- [mpath-cc](./mpath-cc): מנוע שליטת צפיפות enum סטטי רב־אסטרטגיות (`Congestion` משתף `CoreState`, כולל אסטרטגיות `Highspeed`, `Smooth`, `Balanced`, `Fixed` ו־hot switching).
- [mpath-core](./mpath-core): מספרת ARQ רב־נתיבה sans-I/O טהורה, מספקת namespace חבילות מבודד, `FlightRing` fixed-length ring in-flight tracking, sliding bitmap `RecvBitmap`, cross-path 64-bit `SNACK`, `ACK_FREQUENCY` downclocking, `SkipSeq` retirement, `RELIABLE_STREAM` bypass, micro-redundant tail packet cloning ו־`on_datagram_bytes` zero-copy receive path.
- [mpath-punch](./mpath-punch): תיאום חציבת דו־סטאק מקבילית ומימוש רב־אסטרטגיות, עם `DualStackProfile`, `PunchCoordinator` ואסטרטגיות Cone UDP (`0x0200`), NAT סימטרי scanning prediction (`0x0300`), TCP simultaneous open (`0x0400`).
- [mpath-hio](./mpath-hio): runtime אסינכרוני single-core ללא העתקה מבוסס `hio` ו־carrier העברה, מספק `SlabPage`, `LocalSlabPool`, batched TX/RX ו־offload `UDP_SEGMENT` / `ECN_ECT0`, 4-level bitmap `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dynamic hot-add path ו־dead path slot recovery ו־`MpShardHandle`.
- [mpath-boot](./mpath-boot): רמת תיכון חוזרת־נשנה של חציבת דו־סטאק 4 ערוצים, UDP racing, TCP simultaneous open, hot aggregation ו־roaming, לשימוש ישיר על־ידי כלים עליונים כמו `msync` ו־`bbb`.
- [mpath-ssh](./mpath-ssh): ערוץ בקרת SSHv2 אסינכרוני נייבי מבוסס `hio`, ללא צורך בהפעלת `ssh` חיצוני – מעביר `ControlMsg` דרך standard streams.

### צמדי אפליקציה, מנוע סנכרון ו־חבילת סימולציה

- [bbb-term](./bbb-term): מספרת טרמינל ללא runtime dependencies (VT parser, Screen grid diff computation, ANSI incremental rendering ו־local predictive echo engine).
- [bbb](./bbb): טרמינל אינטראקטיבי רב־נתיבה רשת־חלשה בין־פלטפורמי ו־כלי command line single-line, בשילוב חציבת כל־ערוצים של `mpath-boot`, `bbb-term` predictive echo ו־reconnection אוטומטי חלק.
- [msync](./msync): מנוע סנכרון זיגמטי רב־נתיבה מהיר מבוסס FastCDC chunking, range summary comparison, zero-RTT direct push, `Rc<[ChunkMeta]>` ו־per-core SPSC `ComputePool`, adaptive `zstd` passthrough, SSH control bootstrap, OS random fixed multi-port pool ו־decoupled UDP/TCP concurrency.
- [mpath-sim](./mpath-sim): סימולציית רשת אירועים בדידים דטרמיניסטיים, ISP token bucket rate limit, `ChannelData` multiplexed relay `RelayLink`, NAT וירטואלי ב־9 מצבים ו־end-to-end fault injection ו־NAT punch test package (`publish = false`).
