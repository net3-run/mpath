# การ resolve DNS แบบ recursive ด้วย DoH จากหลายแหล่ง

`mpath-doh` เป็น DoH resolver ตาม RFC 8484 ที่พัฒนาบน [hio](https://atomgit.com/net3/hio) รันไทม์อะซิงโครนัสแบบ completion-based ที่ทำงานบนคอร์เดียว เมื่อเริ่มทำงานจะมี bootstrap IP ในตัวสำหรับโหนดเข้ารหัสทั้งในจีน (Alibaba, Tencent, 360) และนานาชาติ (Cloudflare, Google, Quad9) จึงสามารถ resolve แบบแข่งขันพร้อมกันได้โดยไม่ต้องใช้ DNS แบบ plaintext.

ภายในใช้การจัดตาราง hedging แบบปรับตัวได้ แคชที่จำกัดด้วย TTL และการกรอง DNS poisoning เพื่อรับประกันความพร้อมใช้งานและเวลาแฝง โดยตลอดทั้งเส้นทางการทำงานไม่มีการใช้ `Arc` ล็อก หรือ atomic operation.

## การใช้งานและอินเทอร์เฟซ

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // สร้าง resolver แบบแข่งขันจากหลายแหล่ง โดยมี static IP ของโหนด DoH ทั้งในจีนและนานาชาติอยู่ในตัว
    let resolver = DohResolver::new(DohCfg::default());
    // resolve เรคคอร์ด AAAA และ A พร้อมกัน และกรองที่อยู่ที่ถูกปนเปื้อนหรือที่อยู่ที่ไม่ใช่สาธารณะออกโดยอัตโนมัติ
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### การสร้าง resolver

`DohResolver::new` สร้าง resolver แบบ thread-local จาก `DohCfg` อัปสตรีมแต่ละรายการจะผูกกับไวต์ลิสต์ bootstrap IP ของตัวเอง โดยค่าเริ่มต้นจะให้ความสำคัญกับโหนดในจีนก่อน และกระจายลำดับโดยแบ่งกลุ่มตามผู้ให้บริการหลายราย.

### เมธอดสำหรับ resolve

`resolve_a`, `resolve_aaaa`, `resolve_txt` และ `resolve_dual` ต่างใช้การแข่งขันแบบ concurrent hedging เมื่อพบ `NxDomain` จะคง semantics ของคำตอบปฏิเสธจาก authoritative server ไว้; ส่วน `resolve_dual` จะส่งคิวรี AAAA และ A พร้อมกัน เพื่อลดเวลาแฝงในการสร้างการเชื่อมต่อแพ็กเก็ตแรกบนดูอัลสแต็ก.

### การกรองคำตอบ

`is_sane_dns_ip` ตรวจสอบว่าที่อยู่ในคำตอบอยู่ในช่วง IP สาธารณะที่สามารถกำหนดเส้นทางได้ทั่วโลกหรือไม่ พร้อมสกัดกั้นช่วงเครือข่ายส่วนตัว CGNAT (`100.64.0.0/10`), Fake-IP, Teredo และ blackhole IP ที่พบบ่อยจาก DNS poisoning.
