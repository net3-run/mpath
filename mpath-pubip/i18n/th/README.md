# การตรวจจับที่อยู่สาธารณะแบบ Dual-stack และโทโพโลยีเครือข่าย

`mpath-pubip` ให้บริการตรวจจับที่อยู่สาธารณะ IPv4 / IPv6 แบบ Dual-stack อย่างไม่ซิงโครนัสสำหรับการทะลุ NAT แบบหลายเส้นทาง, จำแนกพฤติกรรม STUN จากหลายแหล่ง, เริ่มต้น DHT Mainline ของ BitTorrent บน IPv6 แบบ Cold Start และการรับฟังการเชื่อมต่อใหม่ข้ามแพลตฟอร์มเมื่อการเชื่อมต่อขาดหาย

แยกที่อยู่สาธารณะของอินเทอร์เฟซกายภาพ, ที่อยู่เสมือนของเครือข่าย Overlay และที่อยู่ส่วนตัวในเครือข่ายท้องถิ่นออกจากกัน: การค้นพบที่อยู่สาธารณะดำเนินการโดยผู้ให้บริการจากหลาย ASN ซึ่งลงคะแนนตามฉันทามติขั้นต่ำเพื่อป้องกันไม่ให้โหนดเดียวปลอมแปลง; เครือข่าย Overlay จะระบุ Tailscale / WireGuard / ZeroTier โดยอัตโนมัติ และไม่รวม `docker`, `clash` และ `198.18.0.0/15`

## การใช้งานและอินเทอร์เฟซ

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // เริ่มต้นบริการรับฟังการเปลี่ยนแปลงที่อยู่สาธารณะและเครือข่ายของระบบในเบื้องหลัง
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // รอให้การตรวจจับ STUN แบบ Dual-stack และ BT DHT ครั้งแรกบรรลุฉันทามติขั้นต่ำ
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

บริการตรวจจับและรักษาการเชื่อมต่อแบบ Dual-stack ที่ทำงานใน Event Loop ของ `hio`:

- ตรวจจับ IPv4 และ IPv6 พร้อมกันแบบ Concurrent โดยหากสแต็กใดใช้งานไม่ได้จะไม่ขัดขวางอีกสแต็ก;
- ใช้ตัวแข่งแบบหักล้างที่อิงตาม EWMA RTT และการลดความถี่แบบ Exponential Backoff โดยจัดกลุ่มลงคะแนนตามผู้ให้บริการ (`ConsensusTally`);
- ผสานรวม `PlatformNetMonitor` (ใช้ `AF_NETLINK` บน Linux, `PF_ROUTE` บน macOS และกลับไปใช้การ Poll ข้ามแพลตฟอร์ม) เมื่ออินเทอร์เฟซเครือข่ายหรือเส้นทางเปลี่ยนแปลงจะกระตุ้นการรีเฟรชผ่านหน้าต่าง Debounce

### `DhtProber` และการ Cold Start ด้วย Mirror

สืบค้น Record AAAA ของโหนดราก BitTorrent ผ่าน DoH ของ Alibaba, Tencent และรายอื่น ๆ โดยให้ลำดับความสำคัญผ่าน [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) พร้อมส่งคำขอ BEP 32 / BEP 42 ที่มี `"want": ["n4", "n6"]` หากจำเป็น จะดึงไฟล์ `.torrent` อย่างเป็นทางการของ Ubuntu จาก Mirror ของ TUNA มหาวิทยาลัยชิงหวาและมหาวิทยาลัยวิทยาศาสตร์และเทคโนโลยีแห่งประเทศจีน เพื่อเริ่มต้นเครือข่าย DHT ภายในประเทศที่มีความหน่วงต่ำผ่าน IPv6 Tracker และแพ็กเก็ต `PORT` ของ BT

### การอ่าน Snapshot และการคัดลอกข้ามคอร์

`current` ให้การอ่าน Snapshot ล่าสุดแบบ Thread-local โดยไม่มีการจัดสรรหน่วยความจำ

`replica_channel()` สร้างช่องสัญญาณ SPSC; `add_replica_tx(tx)` ผูกตัวส่งเข้ากับบริการและส่งสำเนา Snapshot ปัจจุบันทันที `spawn_replica_listener(rx)` เริ่มต้นตัวรับฟังภาพสะท้อนใน Worker Core ซึ่งสามารถแชร์ Endpoint สาธารณะได้โดยไม่ต้องพึ่งพา Mutex หรือ Atomic Variable

`trigger_refresh()` ร้องขอให้เบื้องหลังเริ่มการตรวจจับทันที

## ตัวเปิด/ปิดคุณสมบัติ

โดยค่าเริ่มต้นจะไม่เปิดใช้งานส่วนที่ต้องพึ่งพาหนัก ดังนั้น `bbb` และ `msync` ส่วนแกนหลักจึงมีขนาดเล็กโดยไม่มี TLS:

- `doh`: การแปลงชื่อผ่าน DoH ตาม RFC 8484 ซึ่งนำเข้า [mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh) และ TLS/Request Stack ของ `hio`;
- `dht`: การเข้ารหัสและถอดรหัส BitTorrent Mainline DHT ซึ่งเมื่อใช้ร่วมกับ `doh` จะสามารถตรวจจับออนไลน์ได้;
- `mirror`: การ Cold Start ด้วย Mirror สำหรับ IPv6 DHT ซึ่งรวมถึง `doh` และ `dht` โดยปริยาย;
- `netmon`: การรับฟังเหตุการณ์เครือข่ายแบบ Native ผ่าน `AF_NETLINK` ของ Linux / `PF_ROUTE` ของ macOS หากไม่เปิดใช้งานจะกลับไปใช้การ Poll;
- `full`: รวมทั้งหมดข้างต้น

การสะท้อน STUN, การสแกนการ์ดเครือข่ายในเครื่อง, การลงคะแนนฉันทามติ และประเภทการกำหนดค่าจะพร้อมใช้งานเสมอ
