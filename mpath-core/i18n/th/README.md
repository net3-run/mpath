# โปรโตคอลการส่งข้อมูลแบบหลายเส้นทางที่เชื่อถือได้

`MpSession` เป็นสเตตแมชชีนการส่งข้อมูลแบบหลายเส้นทางที่เชื่อถือได้แบบไม่ใช้ I/O: ฝ่ายเรียกนำแพ็กเก็ตที่รับเข้าและ `Instant` เข้าไป แล้วดึงแพ็กเก็ตที่รอส่งออกมา การจับมือ (handshake) พื้นที่หมายเลขแพ็กเก็ตแยกตามเส้นทาง การส่งซ้ำแบบเลือกข้ามเส้นทาง การกำหนดลำดับสตรีมและการควบคุมการคับแน่น (congestion control) ทั้งหมดดำเนินการภายในสเตตแมชชีน

เซสชันเดียวกันสามารถเลือกช่องสัญญาณ `Control` / `Highspeed` / `Smooth` ได้ตามสตรีม แต่ละเส้นทางรักษาสองช่องการควบคุมการคับแน่นคือแบบเร็วสูงและแบบลื่นไหล เส้นทางสามารถเพิ่ม ยกเลิกใช้งาน สืบทอด ณ ตำแหน่งเดิม และผูกใหม่ ใช้ได้กับหลายการ์ดเน็ตเวิร์ก การเดินทาง (roaming) และการสลับเมื่อขัดข้อง

แกนหลักไม่พึ่ง runtime แบบ asynchonous รูปแบบข้อมูลบนสายใช้ [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) เป็นฐาน อัลกอริทึมคับแน่นใช้ [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) และไดรเวอร์ asynchonous ดูที่ [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) และ [hio](https://atomgit.com/net3/hio)

## ประสิทธิภาพ

${ ./bench/overview.md }

## การใช้งานและอินเทอร์เฟซ

```rust
//! แสดงการสร้างคู่ต่อ `MpSession` แบบไม่มี runtime บนคิ울ูปแบ็คในหน่วยความจำ แล้วสลับข้อมูลกัน

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // ดึงแพ็กเก็ตที่รอส่งในรอบนี้ ส่งให้คู่ต่อทีละแพ็กเก็ต
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // ฝั่งเซิร์ฟเวอร์ตั้งค่าพอร์ตโลคอลไว้ก่อน ฝั่งไคลเอนต์เพิ่มเส้นทางฝั่งเซิร์ฟเวอร์เอง
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // จับมือไปมา จนทั้งสองฝ่ายเข้าสู่สถานะ Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // เปิดสตรีมแบบเรียงลำดับเร็วสูง เขียนข้อมูลแล้วปิด
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // ขับเคลื่อนการประกอบใหม่ของคู่ต่อ ดึงบล็อกจากเต็มออกมา
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` สร้างเซสชัน; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` สอบถามสถานะการเชื่อมต่อ

ทางเข้าข้อมูลคือ `on_datagram(path_id, &[u8], now)` และ `on_datagram_bytes(path_id, Bytes, now)` แบบไม่คัดลอก (zero-copy) ค่าที่กลับคืนคือจำนวนไบต์ที่ถูกบริโภค ทางออกข้อมูลคือ `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` หรือใช้ `poll_transmit_into` ของ `TxSink` เพื่อเขียนลงบับเฟอร์พูลของฝ่ายเรียก ณ ที่เดิม `next_timer(now)` คืนค่าเวลาที่ต้องขับเคลื่อนครั้งถัดไป

อินเทอร์เฟซสตรีม: `open_stream(class, ordered)` สร้างสตรีม, `queue_send` / `queue_send_or_return` เขียนข้อมูล, `finish_stream` สิ้นสุดการส่ง, `poll_chunk` ดึง `Chunk { stream, data, fin }`, `set_stream_class` สลับช่องของสตรีมที่กำลังทำงาน ณ ที่เดิม

แพ็กเก็ตที่ไม่เชื่อถือได้ในระดับเซสชันจัดการโดย `max_datagram_payload`, `queue_datagram` และ `poll_datagram`

### การจัดการเส้นทาง

`add_path` / `add_path_with_caps` / `add_path_with_meta` เพิ่มเส้นทางและคืนค่าหมายเลขเส้นทาง `add_path_with_meta` เลือก MTU เริ่มต้นและขีดจำกัดการตรวจตามแฟมิลีที่อยู่: IPv4 เริ่มที่ 1340 ไบต์ ขีดจำกัด 1472, IPv6 เริ่มที่ 1200 ไบต์ ขีดจำกัด 1452, จัมโบ้เฟรมได้ถึง 8972 เมื่อมี `MAY_FRAGMENT` ข้ามการตรวจขึ้น; เมื่อรองรับการไม่แบ่งเฟรม ใช้ `on_path_emsgsize` หดขอบบนแบบไม่ใช้ RTT แล้วตรวจขึ้นแบบขั้นบันไดพร้อมขนาดขั้นตอนการหยุดเร็ว หากแพ็กเก็ตเล็กปกติแต่แพ็กเก็ตใหญ่หายต่อเนื่อง วินิจฉัยว่าเป็นหลุมดำ (black hole) ลดกลับเหลือ 1200 แล้วลองใหม่ตามการถอยหลัง 3, 8, 15, 30 วินาที

- `add_path_at` ใช้ลิงก์ใหม่สืบทอดสล็อตที่ยกเลิกใช้งาน ณ ตำแหน่งเดิม อนุรักษ์สถานะหมายเลขแพ็กเก็ตของเส้นทาง
- `retire_path` / `retire_stale_path` ยกเลิกใช้งานเส้นทางที่ระบุหรือเส้นทางที่ไม่ตอบสนองนานเกินไป, `free_path_slot_cnt` สอบถามจำนวนสล็อตที่เรียกคืนได้
- `rebind_path` ผูกคู่ต่อใหม่เมื่อที่อยู่เปลี่ยน, `find_rebind_path` ค้นหาเส้นทางที่ผูกใหม่ได้
- `on_path_lost` ระบุว่าเส้นทางสูญหาย, `drain_path` ปิดหลังรีดแพ็กเก็ตในระหว่างทางจนหมด
- `register_peer_addr` / `is_known_peer` รักษาที่อยู่คู่ต่อที่ยอมรับได้, `observed_addr` / `announce_observed_addr` จัดการที่อยู่ NAT ที่สังเกตได้

### สตรีม การคับแน่น และแพ็กเก็ต

`StreamClass` แบ่งเป็น `Control` (สัญญาณและการนำทาง), `Highspeed` (ปริมาณสูงฝั่งหน้า) และ `Smooth` (พื้นหลังและดีเลย์ต่ำ); ลำดับการกำหนดคือ `Control > Highspeed > Smooth`, `Smooth` รักษาขีดล่างกันไม่ให้โหยหิว (anti-starvation) `set_congestion_mode(mode, now)` สลับโหมด `mpath-cc` ของทุกเส้นทางที่เชื่อถือไม่ได้

`PathState` มี `Probe`, `Active`, `Standby`, `Draining`, `Closed`, `is_live` ใช้ตรวจสอบว่ายังรองรับทราฟฟิกได้หรือไม่ `CloseReason` แยกการปิดปกติ หมดเวลา พอดี (busy) ผิดโปรโตคอล ปฏิเสธ เวอร์ชันไม่ตรง และเซสชันไม่ตรง

### การเฝ้าสังเกต

`stats()` คืนค่า `SessionStats` ประกอบด้วยสถานะ หมายเลขเซสชัน จำนวนเส้นทาง จำนวนเส้นทางที่ทำงาน หน้าต่างและไบต์ในระหว่างทาง อัตราส่ง (delivery rate) และอัตรา pacing, `srtt` น้อยที่สุด, การรอในคิวสูงสุด, อัตราการแพ็กเก็ตหายสูงสุด, จำนวนแพ็กเก็ตที่ส่งซ้ำ, บับเฟอร์รับและคิวส่ง

`path_stat_into(&mut Vec<PathStat>)` เติมสแนปช็อตต่อเส้นทาง ฟิลด์มี `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu` ส่วน `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` ให้การสอบถามค่ารายตัว

### รูปแบบข้อมูลบนสายและ FEC

โมดูล `wire` ส่งออกเฮดเดอร์ 11 ไบต์ เฟรมแบบประกอบได้, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` และ `PacketKind` ฯลฯ สามารถสร้างหรือตรวจสอบแพ็กเก็ตได้โดยไม่ต้องผ่านเซสชัน

โมดูล `fec` ส่งออก `FecEncoder`, `FecDecoder` และ `FecParityFrame` ให้การแก้ไขข้อผิดพลาดแบบไปข้างหน้า (FEC) ระดับกลุ่มแพ็กเก็ตภายนอกเซสชัน; `fec_group_len` และ `fec_parity_cnt` ใน `MpConfig` ควบคุมสัดส่วนค่าเริ่มต้นภายในเซสชัน

### การกำหนดค่า

| ฟิลด์                              | ค่าเริ่มต้น    | ความหมาย                              |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | MTU เริ่มต้นและขีดจำกัด               |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | หน้าต่างเซสชัน                        |
| `path_max`                         | 32             | ขีดจำกัดจำนวนเส้นทาง                  |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | การยืนยันแบบหน่วงเวลาและลดความถี่     |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | การคงสถานะและหมดเวลาเมื่ออยู่เฉย      |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | ขนาดกลุ่ม FEC และจำนวนแพ็กเก็ตตรวจ    |
| `cc`                               | ค่าเริ่มต้น    | การกำหนดค่าควบคุมการคับแน่นของเส้นทาง |

## รายละเอียดการวัดประสิทธิภาพ

${ ./bench/detail.md }
