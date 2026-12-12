# ลิงก์ Datagram โดยไม่ผูกกับรันไทม์

กำหนดโมเดลลิงก์สำหรับชั้นการส่งข้อมูล โดยแยกออกจากตัวนำผลโซคเก็ต: `LinkAddr` / `LinkMeta` ใช้อธิบายที่อยู่, MTU และความสามารถ ส่วน `AsyncLink` / `OwnedBuf` ใช้อธิบายการรับ-ส่งแบบอะซิงโครนัสที่คืนกรรมสิทธิ์เมื่อเสร็จสิ้น

เอนจินหลายเส้นทางเลือกลิงก์ตาม `LinkAddr` และตัดสินใจเรื่องการจัดการแบบกลุ่ม, GSO, ECN และการสำรวจ MTU ตาม `LinkCaps` โดยไม่จำเป็นต้องทราบว่าชั้นล่างสุดเป็น UDP, TCP, รีเลย์ หรือลูปแบ็กในหน่วยความจำ

รูปแบบสายสัญญาณถูกนำไปใช้จริงโดย [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); ไดรเวอร์อะซิงโครนัสสามารถเชื่อมต่อรวมกับ [hio](https://atomgit.com/net3/hio) ได้

## การใช้งานและอินเทอร์เฟซ

```rust
//! สาธิตการสร้างและการเข้ารหัส-ถอดรหัส `LinkAddr` กับ `LinkMeta` ไปครบวงจร

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // หลังเข้ารหัสแล้วถอดรหัสจากบัฟเฟอร์เดียวกัน ที่อยู่ควรกู้คืนกลับมาได้อย่างสมบูรณ์
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // เมื่อผูกลิงก์ ให้กรอกข้อมูลเมตาแบบคงที่เพียงครั้งเดียว
  let meta = LinkMeta {
    id: LinkId(1),
    kind: LinkKind::UdpV4,
    caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV,
    mtu: 1472,
    gso_max_seg: 1,
    local: addr,
  };
  assert!(meta.kind.is_udp());
  Ok(())
}
```

### `LinkAddr` และ `LinkMeta`

`LinkAddr` ใช้โครงสร้างแบบเดียวกันเพื่อแสดงที่อยู่ลิงก์ประเภทต่างๆ: `kind`, `port_hint`, `ip` ขนาด 16 ไบต์ (IPv4 จะถูกเก็บเป็น `::ffff:a.b.c.d`) และ `scope_id` ซึ่งเข้ารหัสด้วยความยาวคงที่ `ADDR_WIRE_LEN` ไบต์

`unspec(kind)` สร้างที่อยู่ตัวสำรอง; `loopback_v4(port)` สร้างที่อยู่ลิงก์ลูปแบ็ก IPv4 ของ `127.0.0.1` สำหรับการทดสอบและเกณฑ์เปรียบเทียบลูปแบ็ก; `from_socket_addr` / `from_tcp_addr` สร้างจาก `SocketAddr`; `to_socket_addr` จะคืนผลลัพธ์เฉพาะที่อยู่ UDP/TCP เท่านั้น; `is_v4_mapped` ตรวจสอบว่าเป็นIPv4 mapped prefix หรือไม่

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` ตรวจสอบว่าที่อยู่สามารถกำหนดเส้นทางได้ทั่วโลกหรือไม่ โดยยกเว้นเครือข่ายส่วนตัว, CGNAT, Fake-IP, ลูปแบ็ก, link-local และที่อยู่สำหรับเอกสาร; `mpath-pubip` และ `mpath-doh` ใช้ชุดการตรวจสอบนี้ร่วมกัน

`LinkMeta` คือคำอธิบายที่ไม่เปลี่ยนแปลงหลังจากผูกแล้ว: หมายเลขลิงก์ `id`, ประเภท `kind`, ความสามารถ `caps`, ขนาดแพ็กเก็ตสูงสุด `mtu`, จำนวนส่วนสูงสุดของ GSO `gso_max_seg` และที่อยู่ฝั่งท้องถิ่น `local`

### การเข้ารหัส-ถอดรหัส IP แบบเลือกได้

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` ใช้เครื่องหมายตระกูลขนาด 1 ไบต์ (`0` / `4` / `6`) + ที่อยู่ขนาด 4/16 ไบต์ เพื่อเข้ารหัสปลายทาง IPv4/IPv6 แบบเลือกได้ ซึ่งสามารถนำกลับมาใช้ในข้อความระดับควบคุมของ `bbb` และ `msync` ได้

### `LinkKind` และ `LinkCaps`

`LinkKind` ครอบคลุม `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` และ `Custom`; `is_udp` / `is_tcp` / `is_socket` ใช้สำหรับการแยกสาขา

`LinkCaps` คือบิตความสามารถขนาด `u16`:

- `BATCH_SEND` / `BATCH_RECV`: การรับ-ส่งแบบกลุ่ม
- `GSO` / `GRO`: การแบ่งส่วนตอนส่ง (Send Segmentation Offload) และการรวมส่วนตอนรับ (Receive Aggregation)
- `ECN`: อ่านและเขียนเครื่องหมาย ECN ได้
- `IPV6`: ลิงก์ IPv6
- `LOCAL_ONLY`: ใช้งานได้เฉพาะในเครื่องนี้เท่านั้น
- `RELIABLE_STREAM`: ตัวกลางสตรีมที่เชื่อถือได้และเรียงลำดับได้ ข้ามการส่งซ้ำระดับแพ็กเก็ตและการควบคุมความแออัด
- `MULTIPLEX_RELAY`: รูปแบบเฟรมแบบมัลติเพล็กซ์สำหรับรีเลย์
- `MAY_FRAGMENT`: ไม่สามารถรับประกันได้ว่าจะไม่มีการแบ่งแพ็กเก็ต ข้ามการสำรวจ MTU ไปยังระดับสูงกว่า

### `RxMeta`

ข้อมูลเมตาเมื่อการรับเสร็จสิ้น: `len` จำนวนไบต์ที่มีประโยชน์, `src` ที่อยู่ฝั่งตรงข้าม, `gso_seg` จำนวนส่วนที่รวมกัน, `ecn` บิต ECN, `head` ออฟเซ็ตเริ่มต้นของข้อความธรรมดา และ `buf_idx` ดัชนีของสล็อต `plain` สร้างค่าเริ่มต้นที่ไม่มีข้อมูลการลดภาระงาน

### `AsyncLink` และ `OwnedBuf`

`OwnedBuf` คือการนามธรรมของกรรมสิทธิ์ในบัฟเฟอร์แบบพูล: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (คืนค่า `false` หากความจุไม่เพียงพอ), `truncate`, `capacity` รวมถึงตัวเลือก `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend` โดย `Vec<u8>` ได้ implement ฟีเจอร์นี้แล้ว

`AsyncLink<B: OwnedBuf>` ไม่ผูกกับรันไทม์ และ future ที่คืนค่าไม่มีข้อจำกัด `Send`:

- `meta`: คืนค่า `&LinkMeta`
- `send_to(dst, buf)` / `recv_from(buf)`: หลังจากรับ-ส่งแล้วจะคืนบัฟเฟอร์ และคืนค่า `(ผลลัพธ์, buf)`
- `recv_meta_from(buf)`: รับพร้อม `RxMeta`; `recv_meta_bytes` รับข้อมูลเข้า `BytesMut` โดยตรง สำหรับแบ็กเอนด์ที่ไม่รองรับจะคืนค่า `Unsupported`
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: เส้นทางเร็วแบบไม่บล็อก `None` หมายถึง `WouldBlock` หรือไม่รองรับ
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: จองพื้นที่ส่วนหัว, บรรจุข้อมูล ณ ที่ และส่งบัฟเฟอร์ที่เตรียมพร้อมแล้ว
