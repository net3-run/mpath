# การเจาะโหวล์คู่สแต็กและการบูตสตรีปแบบมัลติพาธ

`mpath-boot` ถอดกระบวนการสร้างลิงก์ของแอปพลิเคชันมัลติพาธออกเป็นเลเยอร์บูตสตรีปอิสระ: การสะท้อน STUN, การเจาะโหวล์พร้อมกันผ่าน 4 ช่องทาง (เน็ตสาธารณะกับโอเวอร์เลย์/แลน), การแข่ง UDP, การเปิด TCP พร้อมกัน และการโรมมิ่งเปลี่ยนพอร์ตเมื่อหลุดเน็ต ใช้ร่วมกับ [msync](https://atomgit.com/net3/mpath/tree/main/msync) และ [bbb](https://atomgit.com/net3/mpath/tree/main/bbb)

เลเยอร์ล่างใช้ [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), [mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip), [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) และ [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)

ฝั่งไคลเอนต์ใช้การถอยกลับพร้อมกันตาม RFC 8305: หลังเจาะโหวล์ UDP เริ่มวิ่งได้ 200 ms จะต่อสายหาคู่ข่าย TCP ทั้งหมดพร้อมกัน ใครสำเร็จก่อนเป็นผู้ชนะ ถ้า UDP ถูกบล็อกจะไม่รอจนครบวินโดว์เจาะโหวล์ทั้งหมด โปรไฟล์ตัวเลือกจะสแกนอินเทอร์เฟซเครื่องก่อน ถ้าไม่มี IPv6 สาธารณะหรือ ULA จะข้าม STUN v6

## การใช้งานและอินเทอร์เฟซ

```rust
//! ตัวอย่างการสร้างวิวพอร์ตร่วมกัน, โปรไฟล์ตัวเลือกคู่สแต็ก และตัวกลางแบบระหัส/ไม่ระหัส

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
    // รวมพอร์ต UDP สี่แทร็กและพอร์ต TCP ที่รับฟัง
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // สร้างโปรไฟล์ตัวเลือกเจาะโหวล์จาก IP ที่ปลายทางเห็น และดึงรายการที่อยู่ UDP/TCP
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // ตัวกลางแบบระหัสหรือแบบไม่ระหัสสำหรับใช้สร้างลิงก์ในอนาคต (แบบไม่ตั้งค่า)
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### ตัวกลางขนส่ง

- `PlainCarrier`: ขนส่ง UDP/TCP แบบระหัสผ่าน `HioLink` โดยตรง
- `ObfsCarrier`: ใช้ `ObfsLink` สำหรับแต่ละซับพาท UDP/TCP, รองรับดีรีมัลเพล็กซ์พอร์ตร่วมกัน
- `AeadCarrier`: ตัวกลาง AES-256-GCM แบบ directional, ชุดคีย์สเก็ต 2 ชุดขยายเฉพาะครั้งเดียวและแชร์ผ่าน `Rc` ให้ชุดเจาะโหวล์ทั้งหมด

### พอร์ตพูลและโปรไฟล์ตัวเลือก

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`: ผูกช่อง v4/v6 พร้อมกันของเน็ตสาธารณะและโอเวอร์เลย์ และดำเนินการสะท้อน STUN
- `SharedBootPool`: แคช STUN mapping ของเดมอน, วิว NIC ท้องถิ่น และพอร์ตที่รับฟัง; `fetch_refresh` / `apply_refresh` รองรับอัปเดตแบบเพิ่มทีละส่วนในเบื้องหลังแบบ lock-free
- แมปพอร์ตเกตเวย์: ตอนบูตจะสแกนเกตเวย์ดีฟอลต์, ขอเช่า UDP/TCP ตาม RFC 6886 NAT-PMP / RFC 6887 PCP, ต่ออายุตามระยะเช่าในเบื้องหลังและปล่อยเมื่อ deconstruct ทุกคำขอนำ timeout สั้น ถ้าไม่มีเกตเวย์หรืออยู่ใน CI จะไม่บล็อกการบูต

### การสร้างลิงก์, การรีอูส และการโรมมิ่ง

- `boot_client_p2p` / `boot_server_p2p`: สร้างลิงก์ P2P คู่สแต็กแบบ session เดียวและการรวมเจาะโหวล์เบื้องหลังแบบ hot aggregation
- `boot_mux_client` / `mux_daemon_spray`: สร้างลิงก์แบบ obfuscated หลาย session บนเดมอนพอร์ตร่วมกัน, การสเปรย์ประสาน NAT สมมาตร และการเปิด TCP พร้อมกัน (`obfs_tcp_sim_open`)
- `roam_obfs_udp`: หลังเปลี่ยนเน็ต ใช้พอร์ต UDP ใหม่สแกนและย้าย session มัลติพาธที่มีอยู่
