# เครื่องจำลองเครือข่ายแบบกำหนดผลลัพธ์ได้และ NAT

`mpath-sim` ทำให้โปรโตคอลหลายเส้นทางทำงานในหน่วยความจำล้วน: นาฬิกาเสมือนขับเคลื่อนเหตุการณ์แบบไม่ต่อเนื่อง, เกตเวย์ NAT 9 สถานะตัดสินใจเรื่องการจับคู่และกรอง, ลิงก์กำหนดความหน่วง การสูญเสียแพ็กเก็ต และการจำกัดความเร็วตามที่กำหนดไว้, โค้ดชุดเดียวกันสามารถรันสถานการณ์ WAN ระดับนาทีให้เสร็จในมิลลิวินาทีและผลลัพธ์ทำซ้ำได้

ไม่ผูกติดกับการ์ดเครือข่ายจริง และไม่ขึ้นอยู่กับรันไทม์แบบอะซิงโครนัส, เปิดเผยโหนด socket ลิงก์ และโฮสต์เจาะทะลุผ่าน `SimWorld` เพื่อใช้ขับเคลื่อนกรณีทดสอบยูนิตและกรณีทดสอบรีเกรสชันโดยตรง

## การใช้งานและอินเทอร์เฟซ

```rust
//! สาธิตการสร้าง handshake และการส่งสตรีมหนึ่งชุดในเครือข่ายเสมือนแบบกำหนดผลลัพธ์ได้

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // seed แบบตายตัวทำให้การสูญเสียแพ็กเก็ต ค่าความผันผวน และลำดับเวลาทำซ้ำได้อย่างสมบูรณ์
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

  // ผูก socket เสมือนและรับที่อยู่สาธารณะของฝั่งเซิร์ฟเวอร์
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ขับเคลื่อนเวลาเสมือนครั้งละ 2 ms จนกว่าทั้งสองฝ่ายจะสร้าง handshake เสร็จ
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

  // ส่งสตรีมหนึ่งชุดและอ่านที่ฝั่งตรงข้าม จากนั้นจบด้วย FIN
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
  println!("เวลาเสมือน {:?} รับ {} ไบต์", world.elapsed(), got.len());
  Ok(())
}
```

ดูโค้ดฉบับเต็มได้ที่ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs)

### `SimWorld`

`SimWorld::new(seed)` สร้างแฮนเดิลของโลกรอบที่สามารถโคลนได้, seed และลำดับการดำเนินการเดียวกันจะให้ผลลัพธ์เดียวกัน

- `add_node` / `add_node_with_nat`: เพิ่มโหนดและพฤติกรรม NAT, คืนค่า ID ของโหนด
- `bind_socket` / `bind_socket_with_mtu`: ผูก socket UDP หรือ TCP เสมือนบนโหนด
- `node_pub_addr`: รับที่อยู่สาธารณะของโหนดหลังผ่านการจับคู่ของ NAT
- `set_node_profile` / `set_socket_profile`: แทนที่พารามิเตอร์ของลิงก์
- `set_blackout` / `set_socket_blackout`: จำลองการขัดข้องของลิงก์
- `rebind_nat`: ทำให้โหนดเปลี่ยนที่อยู่ IP สาธารณะ, ครอบคลุมสถานการณ์การโรแหมมิ่ง
- `node_stat`: อ่านค่าสถิติการส่งรับสะสม การสูญเสียแพ็กเก็ต และค่านับ ECN
- `now` / `elapsed` / `advance_by` / `step`: ขับเคลื่อนเวลาเสมือน
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: จับแพ็กเก็ตและบันทึกเส้นทางส่วนหัวทีละแพ็กเก็ต

### `LinkProfile`

อธิบายคุณลักษณะทางกายภาพและของผู้ให้บริการของลิงก์ทางเดียว, ค่าเริ่มต้นคือลิงก์สะอาด 20 ms:

- `prop_delay`, `jitter`: ความหน่วงในการแพร่กระจายและความผันผวนแบบสม่ำเสมอ
- `bw_bps`, `queue_byte_cap`: แบนด์วิดท์คอขวดของ DropTail และขีดจำกัดสูงสุดของคิว
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: ถังโทเค็นแบบอัตราเดียวหรือสองอัตรา, ทิ้งแพ็กเก็ตหรือทำเครื่องหมาย ECN ได้
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: การสูญเสียแพ็กเก็ตแบบอิสระและการสูญเสียแพ็กเก็ตแบบกลุ่มตาม Gilbert-Elliott
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: การจัดลำดับผิดพลาดและจุดยอดความหน่วงแบบหางหนัก
- `ack_compress_span`: รวม ACK ขนาดเล็กเข้าด้วยกัน
- `blackout`, `block_udp`, `mtu`: การตัดลิงก์, บล็อกเฉพาะ UDP, บลั็กโฮล MTU ของเส้นทาง
- `codel_target`, `codel_interval`, `codel_ecn`: การจัดการคิวเชิงรุก CoDel
- `tcp_rto`: เวลารอการส่งซ้ำหลัง TCP แบบเชื่อถือได้สูญเสียเซกเมนต์

`SimLinkStat` สรุปจำนวนไบต์/แพ็กเก็ตที่ส่งรับในแต่ละทิศทาง ตลอดจนสาเหตุการสูญเสียแพ็กเก็ต เช่น แบบสุ่ม คิว ถังโทเค็น NAT MTU CoDel บลั็กโฮล และเครื่องหมาย ECN ค่านับการส่งซ้ำของ TCP

### `SimNat`

`SimNat` เป็นเกตเวย์สถานะจริงที่กำหนดเส้นทางตาม `NatType`: สำหรับ NAT แบบคอนิคัลจะรักษาค่าจับคู่แบบไม่ขึ้นกับเอนด์พอยต์, สำหรับ NAT แบบสมมาตรจะจัดสรรพอร์ตตามทูเพิลปลายทาง, และจัด realise การกรองข้อความขาเข้าแบบไม่ขึ้นกับเอนด์พอยต์ แบบขึ้นกับที่อยู่ และแบบขึ้นกับพอร์ตแยกกัน `with_port_range` สามารถจำกัดหรือขยายช่วงพอร์ตที่จับคู่ได้ เพื่อสร้างสถานการณ์สมมาตรแบบเข้มงวด

### การขับเคลื่อนเซสชัน

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: ขับเคลื่อนการส่งรับและตัวจับเวลาของคู่เซสชันหนึ่งคู่
- `drive_flow_li(world, flow_li, step)`: ขับเคลื่อน `SimFlow` หลายชุดพร้อมกัน โดยใช้โหนดคอขวดร่วมกัน
- `run_pair(world, future_a, future_b, max_sim_dur)`: ตรวจสอบ future สองตัวแบบขนานบนเวลาเสมือน, เหมาะสำหรับกระบวนการอะซิงโครนัส เช่น การเจาะทะลุ

### การเจาะทะลุและรีเลย์

`world.host(node_id)` คืนค่า `SimPunchHost` ซึ่ง implement `mpath_punch::PunchHost`, ทำให้กลยุทธ์เจาะทะลุจริงทำงานบนโหนดจำลองได้ `SimControlPair::new(world, ep_a, ep_b, one_way)` สร้างคู่ของช่องทางการควบคุมที่มีความหน่วงในการแพร่กระจาย, และ implement ทั้ง `ControlChannel` กับ `PunchSignal`

`RelayLink::new(inner, relay_addr, peer_addr, channel)` เพิ่มส่วนหัว `ChannelData` ขนาด 4 ไบต์บนลิงก์ใด ๆ, รีใช้ทราฟฟิกรีเลย์ตามช่องทาง `RelayQueue::push_drop_oldest` และ `PushOutcome` จัดเตรียมคิวที่มีขีดจำกัดและกลยุทธ์การทิ้งข้อมูล, `ChannelDataHdr` รับผิดชอบการเข้ารหัสและถอดรหัสส่วนหัว

### การจับแพ็กเก็ตและเส้นทาง

`PcapWriter` สามารถเขียนข้อมูลในรูปแบบ libpcap เพื่อให้ตรวจสอบด้วย Wireshark ได้; `SimPacketTrace` บันทึกโหนด ประเภทแพ็กเก็ต ลำดับ และขนาดของแพ็กเก็ตที่ส่งแต่ละตัว, ใช้ยืนยันโอเวอร์เฮดและอัตราส่วน FEC

### crate ที่เกี่ยวข้อง

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：เซสชัน sans-I/O ที่ถูกทดสอบ
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：นามธรรมของลิงก์และบัฟเฟอร์
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：นิยามประเภท NAT
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：การรันกลยุทธ์การเจาะทะลุบนโฮสต์จำลอง
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：การนำไปใช้งานของเซสชันเดียวกันบนรันไทม์จริง
