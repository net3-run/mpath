# การจำแนกพฤติกรรม NAT และการเข้ารหัส/ถอดรหัส STUN

`mpath-nat` เป็นไลบรารีระบุ NAT ที่ไม่มี I/O: รวบรวมที่อยู่ที่แมปที่ได้จากการตรวจสอบด้วย STUN เป็นพฤติกรรม NAT 9 ประเภท และตัดสินจากค่าออฟเซ็ตของพอร์ตว่า NAT แบบสมมาตรสามารถคาดการณ์ได้หรือไม่ รวมถึงสามารถเจาะทะลุได้โดยตรงหรือไม่

crate เดียวกันนี้ยังให้บริการเข้ารหัส/ถอดรหัสแพ็กเก็ต Binding ของ STUN ตาม RFC 5389 การวิเคราะห์แพ็กเก็ตการแมปพอร์ตของ NAT-PMP และ PCP ตลอดจนการคำนวณ EWMA และค่าหน่วงเวลาแบบหักล้างที่นำกลับมาใช้ใหม่สำหรับการตรวจสอบพร้อมกัน

## การใช้งานและอินเทอร์เฟซ

```rust
//! สาธิตการเข้ารหัส/ถอดรหัสแพ็กเก็ต Binding ของ STUN และการจำแนกพฤติกรรม NAT

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // เข้ารหัสคำขอและอ่านกลับเพื่อตรวจสอบว่า FINGERPRINT และฟิลด์ตรงกัน
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // สร้างการตอบสนองพร้อมที่อยู่ที่แมปและถอดรหัส
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // ใช้ผลลัพธ์การสังเกตเพื่อตัดสินพฤติกรรม NAT: ที่อยู่ที่แมปไม่เปลี่ยนแปลงและไม่ได้รับการตอบสนองที่ระบุว่ามีการเปลี่ยน IP/พอร์ต
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

ดูโค้ดฉบับเต็มได้ที่ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs)

### `NatType`

อีซูเมอเรชันที่มีค่าได้ 9 ค่า สอดคล้องกับ RFC 5780 และ NAT แบบสมมาตรที่มีขั้นการเพิ่มค่าที่คาดการณ์ได้:

- `OpenInternet`: ที่อยู่สาธารณะของเครื่องตรงกับที่อยู่ที่แมป
- `NoPat`: เป็น IP สาธารณะ แต่พอร์ตถูกเขียนทับแบบ 1:1
- `FullCone`, `Restricted`, `PortRestricted`: NAT แบบกรวยที่การแมปไม่ขึ้นกับปลายทาง โดยแตกต่างกันที่เงื่อนไขการกรองขาเข้า
- `Symmetric`: พอร์ตที่แมปเปลี่ยนแปลงตามที่อยู่ปลายทาง ค่าออฟเซ็ตไม่สามารถคาดการณ์ได้
- `SymUdpFirewall`: อนุญาตเฉพาะปลายทางที่มีบันทึกการส่งออกไปแล้วเท่านั้น ตัวที่อยู่ที่แมปเองไม่เปลี่ยนแปลงตามปลายทาง
- `SymmetricEasyInc`, `SymmetricEasyDec`: พอร์ตเพิ่มขึ้นตามขั้นคงที่ทั้งบวกและลบ สามารถคาดการณ์ได้และนำไปใช้ในการสเปรย์พอร์ต

ตัวช่วยตัดสิน: `is_open`, `is_cone`, `is_easy_sym`, `is_symmetric` การทำซีเรียลไลซ์ใช้ `as_u8` / `from_u8` และ implement `Encode` / `Decode`

### `NatClassifier`

`NatProbeInput` รับข้อมูลสังเกตการณ์ดิบทั้งหมดจากการสำรวจครั้งเดียว:

- `local_addr`: ที่อยู่ bind ของเครื่อง
- `mapped_primary`: ที่อยู่ภายนอกที่เอนด์พอยต์ STUN หลักรายงาน
- `mapped_other`: การแมปที่ได้จากการขอเอนด์พอยต์ STUN ตัวที่สองผ่าน socket เดียวกัน
- `mapped_stun_li`: การแมป STUN ที่อิสระต่อกันหลายรายการที่บันทึกตามลำดับการสอบถาม
- `recv_change_ip_port`, `recv_change_port`: แพ็กเก็ตตอบกลับจากการเปลี่ยน IP/พอร์ตตาม RFC 5780 มาถึงหรือไม่
- `port_sample_li`: พอร์ตที่แมปจากการ bind หลายครั้งตามลำดับ ใช้สำหรับประมาณค่า stride

`NatClassifier::classify(&input)` คืนค่า `NatReport { nat, mapped, stride }` โดย `stride` คือ stride ของพอร์ตที่ประมาณได้ หากไม่สามารถประมาณได้จะเป็น 0

### แพ็กเก็ต STUN

`StunReq` แทน Binding Request โดยมีฟิลด์เป็น `tx_id` ขนาด 12 ไบต์, `change_ip`, `change_port` และ `add_fingerprint` เมธอด `encode_to(&mut buf)` เขียนข้อมูลลงในแพ็กเก็ตและคืนค่าความยาว ส่วน `decode_from(pkt)` ตรวจสอบ magic cookie และ FINGERPRINT `StunResp` มี `mapped` และ `other` เป็นเอนด์พอยต์แบบ optional สองรายการ โดยมีอินเทอร์เฟซ encode/decode แบบเดียวกัน

### การแมปพอร์ต

- `MapRequest` + `MapProtocol`: `encode_natpmp` สร้างคำขอ NAT-PMP ส่วน `encode_pcp` สร้างคำขอ PCP
- `decode_natpmp_map` / `decode_pcp_map`: แปลง response เพื่อได้ `MapLease` หรือ `PcpMapResponse`
- `renew_after_sec`: กำหนดเวลาต่ออายุตาม lease period

### การประมาณค่า latency

`EwmaRtt` ใช้ `record_ok(rtt_us)` รวมตัวอย่างที่สำเร็จ (alpha = 1/4) `record_fail(now_ns)` ถอยกลับแบบ exponential backoff เข้าสู่ cooldown และ `in_cooldown` ตรวจสอบว่ายังอยู่ใน cooldown หรือไม่

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` นำ p75 ของ RTT มาคูณ 1.5 แล้ว clamp ในที่กำหนด เพื่อใช้เป็น hedge delay สำหรับคำขอแบบ concurrent หากไม่มีตัวอย่างจะคืนค่า `fallback`

### crate ที่เกี่ยวข้อง

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec): อ่าน/เขียนข้อมูล binary และ `Encode` / `Decode`
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): ใช้ผลการจำแนกเพื่อเลือกกลยุทธ์ hole punching
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): จำลอง NAT gateway แบบ 9 สถานะ
