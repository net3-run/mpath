# การประสานงานเจาะ NAT ที่ไม่ขึ้นกับรันไทม์

`mpath-punch` มีหน้าที่เชื่อมต่อเส้นทางทั้งสองฝั่งหลังผ่าน NAT: แลกเปลี่ยนประเภท NAT และที่อยู่ที่เป็นไปได้ของทั้งสองฝ่าย เลือกกลยุทธ์เชื่อมต่อโดยตรง แบบ Cone แบบ Symmetric หรือ Relay และเมื่อการตรวจสอบสำเร็จจะส่งต่อลิงก์ที่พร้อมใช้งานกับเซสชันได้ทันที เมื่อ UDP ไม่สามารถใช้งานได้ สามารถเปลี่ยนไปใช้ TCP simultaneous open แทนได้

ตัว crate ไม่จัดการ socket หรือนาฬิกาโดยตรง I/O ทั้งหมดผ่าน `PunchHost` และสัญญาณทั้งหมดถูกอินเจกต์ผ่าน `PunchSignal` ดังนั้นกลยุทธ์ชุดเดียวกันจึงทำงานบนรันไทม์ `hio` จริงใน [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) หรือในตัวจำลองแบบกำหนดผลลัพธ์ได้ [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) ก็ได้

## การใช้งานและอินเทอร์เฟซ

```rust
//! สาธิตการเลือกกลยุทธ์เจาะตามประเภท NAT ของทั้งสองฝ่าย และตรวจสอบแพ็กเก็ตเจาะ

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // NAT แบบ Cone ใช้การคาดการณ์พอร์ตฝั่ง Symmetric สำหรับ NAT แบบ Symmetric ที่คาดการณ์ได้
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // แพ็กเก็ตเจาะมีขนาดคงที่ 32 ไบต์ พร้อม magic และการตรวจสอบ CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // ฝั่งตรงข้ามตอบกลับด้วย Pong พร้อม nonce ของตัวเอง
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

ดูโค้ดฉบับเต็มได้ที่ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs)

### การเลือกกลยุทธ์

`select_punch_method(local, remote)` จะลด `NatType` ของทั้งสองฝ่ายลงเป็น `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`) จากนั้นค้นตารางตัดสินใจเพื่อให้ได้ `PunchMethod`:

- `Direct`: ทั้งสองฝ่ายอยู่บนเครือข่ายสาธารณะ เชื่อมต่อโดยตรงได้
- `Cone`: ฝ่ายใดฝ่ายหนึ่งเป็น Open หรือทั้งสองฝ่ายเป็น Cone
- `SymToCone`: การผสมระหว่าง Cone กับ Symmetric
- `BothEasySym`: ทั้งสองฝ่ายเป็น NAT แบบ Symmetric ที่มีขั้นตอนการคาดการณ์ที่คาดเดาได้
- `TcpSimOpen`: ผู้เรียกใช้เป็นผู้ออกเลือกใช้ `TcpPuncher` แยกต่างหากเมื่อเส้นทาง UDP ใช้ไม่ได้ ตารางตัดสินใจจะไม่คืนค่านี้
- `RelayOnly`: ฝ่ายใดฝ่ายหนึ่งไม่ทราบประเภทหรือเป็น Hard Symmetric ใช้ได้เฉพาะ Relay เท่านั้น

### `PunchProfile` และที่อยู่ที่เป็นไปได้

`PunchProfile` มี `nat`, ขั้นตอนการคาดการณ์ `stride`, `nonce` สำหรับตัดสินความขัดแย้ง และ `Candidate` ได้สูงสุด `MAX_CANDIDATE_CNT` รายการ `Candidate` ประกอบด้วย `LinkAddr`, ลำดับความสำคัญ และว่าใช่ที่อยู่แบบสะท้อนหรือไม่ มีการ implement `Encode` / `Decode` และนำไปใส่ใน payload ของข้อความควบคุมได้โดยตรง

### `PunchPacket`

แพ็กเก็ตเจาะขนาดคงที่ 32 ไบต์ หลัง magic และเวอร์ชันเรียงตามลำดับ: `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq` ท้ายสุดเป็น CRC32 ขนาด 4 ไบต์

- `ping(session_token, sender_nonce, seq)` สร้างแพ็กเก็ตเจาะ
- `pong(local_nonce)` สร้างแพ็กเก็ตตอบกลับ
- `encode_to(buf)` เขียนข้อมูลแล้วคืนความยาว
- `decode_verify(pkt)` ตรวจสอบความยาว, magic, เวอร์ชัน และ CRC32

### `PunchCoordinator`

ขั้นตอนการทำงานครบถ้วนในการประสานงานเจาะหนึ่งครั้ง:

- `negotiate(signal, local, req_id)` แลกเปลี่ยน `PunchProfile` กำหนด `GlareRole` จากขนาดของ `nonce` และคืนค่า profile ของฝั่งไกล วิธีการที่เลือก และบทบาท
- `run_strategy(peer_key, role, ctx, strategy)` ดำเนินการกลยุทธ์ภายใต้การป้องกันของ backoff, blacklist และ mutex สำหรับเจาะแบบ Symmetric คืนค่า `Vec<PunchedPath>`

`resolve_glare` เป็นการตัดสินกรณีทั้งสองฝ่ายเริ่มพร้อมกันแบบกำหนดผลลัพธ์ได้ `PunchBackoff` ถอยกลับแบบทวีคูณตามจำนวนครั้งที่ล้มเหลว `PunchBlacklist` บล็อกฝั่งตรงข้ามชั่วคราวหลังจากล้มเหลวติดต่อกัน `SymPunchLock` รับประกันว่าเจาะแบบ Symmetric ที่ใช้ทรัพยากรสูงมีเพียงตัวเดียวในแต่ละขณะ

### กลยุทธ์ในตัว

- `ConePuncher`: หลังแลกเปลี่ยนที่อยู่ที่เป็นไปได้แล้ว ส่งแพ็กเก็ตเจาะสองทาง เหมาะสำหรับ NAT แบบ Cone
- `SymPuncher`: `sym_to_cone()` ใช้สำหรับ Cone ต่อ Symmetric และ `both_easy_sym()` ใช้สำหรับทั้งสองฝ่ายเป็น Symmetric ที่คาดการณ์ได้ ภายในใช้ `PortSpray` กระจายการตรวจสอบไปยังพอร์ตใกล้เคียงกับพอร์ตที่คาดการณ์
- `TcpPuncher`: ใช้พอร์ตท้องถิ่นเดียวกันเพื่อเปิด TCP พร้อมกันและตรวจสอบการเชื่อมต่อ

ทั้งหมด implement `PunchStrategy` โดยมี `method`, `signal_range`, `initiate` และ `respond` ซึ่ง `PunchCoordinator` จะเรียกใช้

### `PunchHost` และ `PunchSignal`

`PunchHost` เป็นนามธรรมสำหรับ I/O และนาฬิกา: จัดสรร/คืนบัฟเฟอร์, ผูก UDP, ผูกพูลพอร์ต, เปิด TCP พร้อมกัน, หน่วงเวลา, รับเวลาปัจจุบัน, ที่อยู่แบบสะท้อน และการตั้งค่า TTL การ implement จริงดูที่ `HioPunchHost` และ `ObfsPunchHost` ใน `mpath-hio` ส่วนการ implement สำหรับจำลองดูที่ `SimPunchHost`

`PunchSignal` ต้องการเพียงส่งและรับ `ControlMsg` เท่านั้น `CtlPunchSignal` สามารถ adapter `mpath_ctl::ControlChannel` ใด ๆ ให้เป็นช่องสัญญาณได้

### crate ที่เกี่ยวข้อง

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): ประเภท NAT และขั้นตอนการคาดการณ์
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): ข้อความควบคุมและช่องสัญญาณ
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): นามธรรมของลิงก์และที่อยู่
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): โฮสต์ socket จริง。
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim): โฮสต์แบบกำหนดได้และการจำลอง NAT。
