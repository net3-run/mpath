# สถาปัตยกรรมส่งข้อมูลมัลติพาทมัลติพาเยอร์

`mpath` เป็นโปรโตคอลสแต็กการส่งข้อมูลมัลติพาทอิสระ ออกแบบสำหรับโหนดข้ามแพลตฟอร์มที่มี latency สูง packet loss สูง และ computational power จำกัด โดยใช้ `hio` เป็น unified async driver แบบ completion-based/readiness-based พร้อม zero-copy buffer pool แยกส่วนการ bootstrap ระนาบควบคุม การเจาะทะลุ NAT การส่ง/รับแบบมัลติพาเยอร์ และการควบคุม congestion ต่อสตรีมออกเป็นตระกูล crate ปลั๊กอินได้

## ขอบเขตโมดูลและโทโพโลยีการพึ่งพา

```mermaid
flowchart TD
  App["แอปพลิเคชันระดับบนหรือเครือข่ายเสมือน"] --> Boot["mpath-boot (เจาะทะลุ 4 ช่อง dual-stack, STUN, เปิด TCP พร้อมกันและการ bootstrap แบบ multiplex)"]
  Msync["msync (เอนจินซิงค์_INCREMENTAL มัลติพาทและ command line)"] --> Boot
  Bbb["bbb (เทอร์มินัลเครือข่ายประสิทธิภาพต่ำข้ามแพลตฟอร์มพร้อม predicted state และการเชื่อมต่อใหม่แบบ seamless)"] --> Boot
  Bbb --> BbbTerm["bbb-term (state machine  순수สำหรับ VT parsing, ซิงค์_INCREMENTAL และ local prediction)"]
  Boot --> Hio["mpath-hio (hio zero-copy runtime, พาเยอร์ UDP/TCP และเลเยอร์ประกอบ)"]
  Boot --> Obfs["mpath-obfs (stream obfuscation บน ihash และ session demultiplexing O(1))"]
  Boot --> Punch["mpath-punch (strategies เจาะทะลุ dual-stack, DualStackProfile และ coordinator)"]
  Boot --> PubIp["mpath-pubip (การตรวจหา IP ภายนอก dual-stack, BT IPv6 DHT และการ监听เหตุการณ์เครือข่าย)"]
  Boot --> Ssh["mpath-ssh (ช่องทางควบคุม SSHv2 บน hio นาทิศ)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (DoH resolution แบบ multi-source และการกรอง poisoning)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (state machine มัลติพาทแบบ sans-I/O)"]
  Hio --> Ctl["mpath-ctl (การ bootstrap ควบคุมและ signaling แบบรวม)"]
  Hio --> Punch
  Hio --> Link["mpath-link (ที่อยู่ลิงก์และ AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion และ static enum หลาย policy)"]

  Sim["mpath-sim (publish=false discrete network simulation และ relay แบบ multiplex)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## การประสานระนาบควบคุมและกระบวนการเจาะทะลุ

`mpath-ctl` พึ่งพาสภาพ `mpath-codec` และ `thiserror` เท่านั้น ไม่ couple กับ NAT classification, เจาะทะลุ strategy หรือ data plane. สัญญาณควบคุมทุกประเภทถูกรีดาร์ทรูมผ่าน unified message envelope `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }`:

- `0x0000..=0x00FF`: การ initialize เซสชันและ negotiation metadata มัลติพาท
- `0x0100..=0x01FF`: การแลกเปลี่ยน punch profile และ collision avoidance ทั้งสองฝั่ง
- `0x0200..=0x02FF`: สัญญาณเจาะทะลุ Cone UDP หลายพортแบบประสาน
- `0x0300..=0x03FF`: การคาดการณ์พорт symmetric NAT และ sweep punch signaling
- `0x0400..=0x04FF`: การประสาน simultaneous open ของ TCP
- `0x8000..=0xFFFF`: การขยายควบคุมแบบ custom สำหรับงานระดับบน

```mermaid
sequenceDiagram
  participant A as โหนด A (mpath-hio / simulation)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as โหนด B

  A->>Ctl: สร้างลิงก์ช่องทางควบคุม (SSH stdio / relay / direct)
  Ctl-->>B: สร้างช่องทางควบคุม bidirectional แบบ reliable
  Note over A,B: fallback path พร้อมแล้ว สามารถสร้างเซสชันผ่าน RelayLink ได้แบบ zero-wait

  par ระยะที่ 1: การแลกเปลี่ยน profile และการตัดสินบทบาท (0x0100)
    A->>B: PunchProfile (NatType, candidate address, local_nonce)
    B->>A: PunchProfile (NatType, candidate address, remote_nonce)
  end
  Note over A,B: เมื่อทั้งสองฝั่งเจาะทะลุพร้อมกัน ใช้ local_nonce > remote_nonce stateless เพื่อทำลาย deadlock กันชน

  alt เงื่อนไข direct connect เป็นไปตาม
    Note over A,B: เลือก strategy ตาม NAT matrix 9x9 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate สัญญาณประสานเวลา
    B-->>A: PunchStrategy::respond ตอบกลับและ bind local socket
    A<-->B: concurrent probe บน handle เดียวกันและ validation ของ PunchPacket
    Note over A,B: handover Vec<PunchedPath> ไปยัง mpath-core แบบ zero-fd-switch สำหรับ aggregation มัลติพาท
  else ถูกบล็อกโดย symmetric wall หรือ path timeout backoff
    Note over A,B: เข้า backoff พร้อม blacklist protection ปล่อย RelayLink เป็น fallback
  end
```

## การออกแบบอสังโครนและซีโร่ค็อปปี้

- การส่งมอบ ownership แบบ completion: `AsyncLink<B: OwnedBuf>` คืน ownership ของบัฟเฟอร์กลับทางเดิมผ่าน `send_to(dst, buf)` และ `recv_from(buf)` ทำงานร่วมกับ `SlabPage` และ `LocalSlabPool` ให้ zero-heap-allocation ในสภาวะ steady-state บน Linux จะ enable `UDP_SEGMENT` batch อัตโนมัติ ส่วน Windows และ macOS ทำงานได้แบบ seamless
- การแยกส่วนระนาบควบคุมและระนาบข้อมูล: `ControlBootstrap` และ `ControlChannel` รับผิดชอบเฉพาะ initial signaling bootstrap และการกระจายข้อความแบบไม่ couple รองรับ SSH stdio, relay, custom transport หรือ direct bootstrap
- เจาะทะลุแบบสมมาตรและปลั๊กอินได้: `PunchStrategy<B, H>` รวม ฝั่ง active `initiate` และ ฝั่ง passive `respond` ไว้ในที่เดียว policies ของ Cone, Sym (รวม EasyTier 84/25 socket array และ full-cycle LCG port spray) และ TCP simultaneous open ถูก integrate เข้า `mpath-punch` ทั้งหมด; `DualStackProfile` แข่งขันพร้อมกันบน 4 ช่องอิสระ ได้แก่ public IPv4, public IPv6, overlay/LAN IPv4 (Tailscale / LAN) และ overlay IPv6 ช่องแรกที่มาถึงสร้างเซสชันทันที ช่องที่เหลือถูก hot-aggregate แบบ online ผ่าน `HioMpPathAdder`; path MTU ใช้ IPv4 `1340->1472 B` และ IPv6/overlay `1200->1452 B` เป็นครอบครัวแยก probe ผสาน `dont_frag_ok` protection, `EMSGSIZE` zero-RTT upper-bound narrowing และการตรวจ black hole แบบ mixed-flow เพื่อลดระดับแล้ว re-probe ตามความจำเป็น
- มัลติพาทอสังโครนแบบไม่ block และ scheduling congestion ต่อสตรีม: แต่ละ path ที่ block จะถูก drain โดย TX task แยกแบบอสังโครน กำจัด head-of-line blocking ของ slow path; `StreamClass` มอบ `Highspeed` (แยกส่วน delay gradient กับ random loss, trTCM rate limit adaptive unlock เพื่อ re-probe) ให้สตรีม throughput สูงและ on-demand มอบ `Smooth` ให้ background sync stream พร้อม ECF/BLEST heterogeneous RTT scheduling เพื่อหลีกเลี่ยง mixed public กับ low-latency tunnel ที่ทำให้เกิด reordering block; TCP sub-path ที่ declare `RELIABLE_STREAM` จะ skip packet-level retransmit และ secondary congestion control

## การเลือกใช้ network simulation และเฟรมเวิร์กฝังใน

เปรียบเทียบโซลูชัน network simulation ที่พบบ่อยใน Rust:

| โซลูชัน                  | กลไกการดำเนินงาน                                                              | ระดับที่ใช้                                    | ความเข้ากันได้กับ `hio` และ state machine การส่ง                                                                                                |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | virtual clock แบบ deterministic และ composable queue                          | UDP / QUIC protocol stack                      | แนวคิดใกล้เคียงที่สุด แต่ไม่ได้ native-adapt `AsyncLink<OwnedBuf>` และมัลติพาท NAT matrix                                                       |
| `turmoil`                | intercept `tokio::net` แล้ว inject delay และ packet loss                      | บริการ distributed บน Tokio                    | bind กับ `tokio` ไม่เหมาะกับ sans-I/O และ `hio`                                                                                                 |
| `madsim`                 | แทนที่ Tokio runtime และ hijack clock กับ random source                       | การทดสอบ cluster แบบ deterministic บน Tokio    | bind `tokio` แข็งแรง นำ runtime coupling สูงเข้ามา                                                                                              |
| `Linkem`                 | Linux `netns` และ virtual NIC แบบ `netem` ใน kernel                           | stress test black-box ด้วย binary จริงบน Linux | ต้อง root privilege บน Linux ไม่สามารถ reproduce แบบ millisecond ได้บน macOS locally                                                            |
| [mpath-sim](./mpath-sim) | discrete event clock แบบ deterministic, `LinkProfile` และ virtual NAT 9 สถานะ | protocol core, punch engine และ `hio` driver   | zero external runtime dependency รองรับ millisecond-level reproduction ของ WAN packet loss, ISP token bucket rate limit และ NAT punch ภายใน 10s |

แพ็กเก็ต simulation ตั้ง `publish = false` ใน `Cargo.toml` ประเด็นควร reproduce และ fix แบบ offline ใน [mpath-sim](./mpath-sim) ก่อน แล้วจึงทำ public-network testing แบบ multi-node

## รายชื่อโมดูล

Workspace ประกอบด้วย 17 แพ็กเก็ต high-cohesion เปิด zero `Arc` / `Mutex` / atomic variable แบบเต็มและ static gate แบบ `ihash` ทั้งหมด:

### เลเยอร์ interface พื้นฐานและ protocol

- [mpath-codec](./mpath-codec): เอนโคดเดอร์/ดีโค้ดเดอร์แบบ binary กำหนด `Reader`, `Writer`, `Encode` และ `Decode`
- [mpath-link](./mpath-link): โมเดลที่อยู่ลิงก์และ capability bits แบบไม่ couple กับ runtime กำหนด `AsyncLink<B: OwnedBuf>` แบบ zero-copy อสังโครน
- [mpath-ctl](./mpath-ctl): abstractions ของการ bootstrap ระนาบควบคุมและช่องทาง signaling แบบ decoupled กำหนด `ControlBootstrap`, `ControlChannel`, `PeerEndpoint` และ `ControlMsg` แบบ domain-separated
- [mpath-doh](./mpath-doh): DoH resolver แบบ multi-source RFC 8484 บน `hio` ฝัง whitelist IP bootstrap ทั้งในและต่างประเทศ, hedging race และ poisoning filter
- [mpath-nat](./mpath-nat): โมเดล `NatType` 9 สถานะ, STUN encoding/decoding RFC 5389, `NatClassifier` และ stateless codec ของ NAT-PMP (RFC 6886) / PCP (RFC 6887)
- [mpath-pubip](./mpath-pubip): การตรวจหา public IPv4 / IPv6 แบบ dual-stack, การแยก track ที่อยู่ overlay (Tailscale/WireGuard), BT IPv6 Mainline DHT (BEP 32 / BEP 42) พร้อม university mirror cold start, cross-platform disconnection event listening และ cross-core SPSC cache
- [mpath-obfs](./mpath-obfs): รองรับ `ihash` obfuscation header แบบเร็วสูง (20 bytes) และ single-pass hardware `AES-128/256-GCM` / `AEGIS-128L` AEAD (32 bytes) ผสาน session demultiplexing `O(1)` กับ 2048-bit sliding window replay protection

### เลเยอร์ congestion control, kernel, punch และ runtime

- [mpath-cc](./mpath-cc): เอนจิน congestion control แบบ static enum หลาย policy (`Congestion` promote shared `CoreState` ครอบคลุม policy `Highspeed`, `Smooth`, `Balanced`, `Fixed` พร้อม hot switch)
- [mpath-core](./mpath-core): state machine มัลติพาท ARQ แบบ pure sans-I/O ให้ independent packet number space, `FlightRing` แบบ fixed-length ring สำหรับ in-flight tracking, sliding bitmap `RecvBitmap`, cross-path 64-bit `SNACK`, `ACK_FREQUENCY` frequency reduction, `SkipSeq` retirement, `RELIABLE_STREAM` bypass, micro-redundancy tail packet cloning และ zero-copy reception path ของ `on_datagram_bytes`
- [mpath-punch](./mpath-punch): การประสานเจาะทะลุแบบ concurrent dual-stack และการ implement หลาย policy ฝัง `DualStackProfile`, `PunchCoordinator` และ strategies Cone UDP (`0x0200`), symmetric NAT predictive sweep (`0x0300`), TCP simultaneous open (`0x0400`)
- [mpath-hio](./mpath-hio): runtime อสังโครนแบบ zero-copy single-core บน `hio` พร้อมพาเยอร์การส่งข้อมูล ให้ `SlabPage`, `LocalSlabPool`, batch send/receive พร้อม `UDP_SEGMENT` / `ECN_ECT0` offload, 4-level bitmap `MuxTimerWheel`, `HioUdpLink`, `TcpLink` / `TcpListener`, `HioPunchHost`, `HioMpMux`, `HioMpPathAdder` dynamic hot-add path และ dead path slot recycling พร้อม `MpShardHandle`
- [mpath-boot](./mpath-boot)：เลเยอร์ที่นำกลับมาใช้ใหม่ได้สำหรับเจาะรู 4 ช่องแบบสแต็กคู่ การแข่งความเร็ว UDP การเปิด TCP พร้อมกัน การรวมกลุ่มแบบร้อน และการนำทาง roaming ให้เครื่องมือระดับบน เช่น `msync` และ `bbb` สามารถเชื่อมต่อได้โดยตรง。
- [mpath-ssh](./mpath-ssh): ช่องทางควบคุมระนาบ SSHv2 อสังโครน implement แบบ native บน `hio` ไม่ต้อง spawn `ssh` process ภายนอก ส่ง `ControlMsg` ได้ผ่าน standard stream

### เทอร์มินัลแอปพลิเคชัน เอนจินซิงค์_INCREMENTAL และแพ็กเก็ต simulation

- [bbb-term](./bbb-term): state machine ของเทอร์มินัลแบบ zero runtime dependency (VT parser, Screen grid diff calculation, ANSI incremental rendering และ speculative echo engine ระดับโลคอล)
- [bbb](./bbb): เทอร์มินัล interactive มัลติพาทข้ามแพลตฟอร์มสำหรับเครือข่ายประสิทธิภาพต่ำพร้อมเครื่องมือ execute คำสั่งแบบ single-line ผสาน `mpath-boot` เจาะทะลุทุกช่อง, `bbb-term` predicted echo และการ auto-reconnect แบบ seamless
- [msync](./msync): เอนจินซิงค์_INCREMENTAL มัลติพาทความเร็วสูงบน FastCDC chunking, range digest comparison, zero-RTT incremental direct push, `Rc&lt;[ChunkMeta]&gt;` และ per-core SPSC `ComputePool`, adaptive `zstd` pass-through, SSH control bootstrap, OS random-fixed multi-port pool และ decoupled concurrent UDP/TCP
- [mpath-sim](./mpath-sim): discrete event network simulation แบบ deterministic, ISP token bucket rate limiting, `ChannelData` multiplexed relay `RelayLink`, virtual NAT 9 สถานะ และ end-to-end fault injection พร้อมแพ็กเก็ตทดสอบ NAT punch (`publish = false`)
