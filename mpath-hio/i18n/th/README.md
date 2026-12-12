# เลเยอร์การปรับให้เข้ากันสำหรับการส่งข้อมูลแบบหลายเส้นทางบน hio

`mpath-hio` เชื่อมเซสชัน sans-I/O ของ [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) เข้ากับรันไทม์ของ [hio](https://atomgit.com/net3/hio)

งาน Reactor เดียวถือสถานะเซสชัน งานรับ-ส่งจำนวนหนึ่งขับเคลื่อนลิงก์ระดับล่าง ผู้เรียกข้ามเธรดสื่อสารกับ Reactor ผ่านแฮนเดิลชิ้นส่วนที่มีขอบเขต Crate นี้ออกแบบมาเพื่อปรับให้เข้ากันเท่านั้น: พูลเพจแบบ zero-copy, ตัวกลาง UDP/TCP, การ multiplex พอร์ตที่แชร์ และโฮสต์เจาะทะลุ โดยไม่ซ้ำรันไทม์และสเก็ตชูลิ้งของ hio

## เปรียบเทียบประสิทธิภาพ

${ ./bench/overview.md }

## การใช้งานและอินเทอร์เฟซ

```rust
//! แสดงการตั้งเซสชัน UDP หลายเส้นทางสองลิงก์บนรันไทม์ hio และส่งข้อมูลผ่านสตรีมเดียว

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // ฝั่งเซิร์ฟเวอร์จับคู่ลิงก์ UDP สองเส้นกับพอร์ต 0 จะยึดพอร์ตจริงก็ต่อเมื่อ accept แล้ว
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // ฝั่งไคลเอ็นต์จับคู่ลิงก์สองเส้นกับที่อยู่อันเดียวกัน และสร้างเส้นทางสมมาตรสองเส้นด้วยที่อยู่จริงของเซิร์ฟเวอร์
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // เปิดสตรีมเรียงลำดับความเร็วสูง ส่งแล้วปิดทิศการเขียนพร้อม FIN ทันที
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("รับ {} ไบต์", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

โค้ดทั้งหมดดูได้ที่ [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs)

### `SlabPage` และ `LocalSlabPool`

`SlabPage` คือเพจแบบใช้ซ้ำได้จาก arena เฉพาะเธรด `SLAB_CAP` อยู่ที่ 2 KiB ทำหน้าที่ตาม `mpath_link::OwnedBuf` และใช้เคอร์เซอร์หัวบันทึกพื้นที่สำรอง:

- `clear` / `copy_from` / `try_copy_from`: ใช้พื้นที่หน่วยความจำเดิมเขียนเนื้อหาใหม่
- `reserve_head` / `advance` / `unadvance`: เพิ่ม/ตัดส่วนหัวที่ลิงก์แบบ in-place โดยไม่ต้องย้าย payload
- `prepare_for_rx` / `prepare_len`: จัดความยาวและช่วงเขียนได้ก่อนรับข้อมูล

`LocalSlabPool::new(prealloc)` แยกส่วน arena ล่วงหน้า, `take` ดึงเพจค่าเริ่มต้น, `take_for(cap)` ดึงเพจเล็กที่สุดที่รองรับ `cap` ได้, `SlabPage` คืนเข้าพูลทันทีเมื่อ `Drop`, `trim_idle_rss` คืนเพจกายภาพให้ระบบเมื่อสถานะว่าง

### ตัวกลาง UDP และ TCP

`HioUdpLink` ห่อ UDP socket ที่ปรับแต่งแล้ว ทำหน้าที่ตาม `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: ซ็อกเก็ตเดี่ยวหรือพูลพอร์ตแบบลำดับ
- `bind_reuse_port`: แชร์พอร์ตเดียวกันสำหรับ worker หลายคอร์ ให้เคอร์เนลกระจายตามสตรีม
- สร้างแล้วตรวจ GSO และ `UDP_GRO` ของ Linux; `with_mtu` ล้างค่า MTU ของเส้นทางที่ประกาศมา
- `set_ttl` ตั้งค่า TTL ของ IPv4 หรือ hop count ของ IPv6 `set_ecn` สลับเครื่องหมาย ECN ฝั่งขาออก

`TcpLink` ให้สตรีมที่เชื่อถือได้พร้อมการแบ่งเฟรม `[u16_be ความยาว | เพย์โหลด]` ประกาศ `LinkCaps::RELIABLE_STREAM` และรองรับการส่ง/รับเฟรมผ่านเฮดเดอร์ 2 ไบต์ที่สำรองไว้พร้อมบัฟเฟอร์อะแดปเตอร์ `BytesMut` แบบ zero-copy (มี `recv_frame_bytes_mut` สำหรับตัดเฟรม `BytesMut` ที่ควบคุมได้โดยตรง) `connect` สร้างการเชื่อมต่อ `connect_reuse` และ `sim_open_reuse` รองรับ TCP Simultaneous Open `TcpListener::bind` และ `accept` รับการเชื่อมต่อ `TcpError` และ `TcpResult` รวบรวมข้อผิดพลาด

### `HioMpConn` และ `HioMpListener`

`HioMpConn` คือแฮนเดิลการเชื่อมต่อสำหรับเซสชันเดียว Reactor ระดับล่างยังทำงานจนกว่าจะปิด:

- `connect(link_li, peer_addr_li, cfg)`: ฝั่งไคลเอ็นต์ dialing สร้างเส้นทางเป็นคู่ตาม `(link, peer_addr)`
- `listen(link_li, cfg)`: ฝั่งเซิร์ฟเวอร์สร้างเซสชันบนลิงก์ที่ bind แล้ว
- `from_punched(role, path_li, cfg)`: ใช้ `PunchedPath` ที่ได้จากการเจาะทะลุโดยตรง ให้ความสัมพันธ์หนึ่งต่อหนึ่งระหว่างฝั่งใกล้และไกล
- `handle()`: ได้ `&MpShardHandle` สำหรับ worker ข้ามคอร์
- `local_addr_li()`: ที่อยู่ bind ของลิงก์ระดับล่าง
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: เพิ่มเส้นทางแบบ hot-add ไปยังเซสชันที่กำลังทำงาน
- `path_delivered_li()` / `path_rx_byte_li()`: รวบรวมไบต์ที่ acked / RX ทีละเส้นทาง
- `telemetry()`: แฮนเดิลอ่าน telemetry แบบ non-owning
- `into_handle()`: ใช้แฮนเดิลเพื่อยก `MpShardHandle` ออกไปข้ามเธรด

`HioMpListener::plan(addr, port_cnt, cfg)` บันทึกแผน bind เท่านั้น `accept` จะ bind พอร์ตภายในรันไทม์ hio แล้วคืนฝั่งเซิร์ฟเวอร์ `HioMpConn<HioUdpLink>`; `plan_addr_li` นำที่อยู่เฉพาะกลับมาใช้ใหม่

### แฮนเดิลเซสชันที่แชร์ `MpSessionHandle`

`HioMpConn` และ `MuxSessionHandle` ต่างใช้ `Deref` เพื่อใช้ `MpSessionHandle` ร่วมกัน วิธีสำหรับสตรีม ดาตาแกรม handshaking และสถิติ implement แค่ครั้งเดียว:

- `open_stream` / `send` / `recv`: สตรีมที่เชื่อถือได้
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: ดาตาแกรมแบบไม่รับประกัน
- `close`: ปิดแบบ graceful
- `wait_established` / `is_established`: รอหรือตรวจว่า handshaking เสร็จหรือยัง
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: สถิติและสแนปช็อตเส้นทาง
- `handle()`: ได้ `MpShardHandle`

### `MpShardHandle`

แฮนเดิลที่มีขอบเขตระหว่างคอร์รูตินข้ามคอร์กับ Reactor รองรับ `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, ส่ง-รับดาตาแกรม และ `close` ช่วยกันไม่ให้ความสถานะ `Rc<RefCell<_>>` ของเซสชันหลุดออกนอกเธรด Reactor

### `HioMpMux` และ `MuxSessionHandle`

`HioMpMux` นำพอร์ต UDP ที่แชร์และพอร์ต TCP listener เดียวมาใช้งานซ้ำตาม ID เซสชันแบบ obfuscated:

- `new(udp_li, tcp_listener_li)`: เริ่ม multiplexer เธรดเดียว
- `register(key, cfg)`: จดบันทึกเซสชันด้วย `ObfsKey` คืน `MuxSessionHandle`
- `attach_udp_link` / `attach_tcp_link`: เชื่อมตัวกลางแบบ roaming หรือ fallback เข้ากับเซสชันที่มี
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: การสอบถามฝั่งจัดการ
- `send_punch`: ส่งแพ็กเก็ตเจาะทะลุแบบ obfuscated ออกจากซ็อกเก็ต UDP ที่แชร์
- `dial_mux_tcp`: dial ไปยังพอร์ต TCP listener ที่แชร์ของฝั่งตรงข้ามแล้วทำ authentication

`MuxSessionHandle` คือแฮนเดิลเซสชันเดียวที่จดบันทึกไว้ใน `HioMpMux`:

- `session_id()`: เลขที่เซสชัน
- `path_cnt()`: จำนวนเส้นทางปัจจุบันที่จดใน multiplexer
- วิธีสตรีม ดาตาแกรม handshaking และสถิติที่เหลือใช้ `Deref` เพื่อใช้ `MpSessionHandle` ร่วมกัน

`mux_driver_cfg`, `mux_runtime_builder` และ `tcp_rx_cap` กำหนดค่าแนะนำสำหรับฝั่งเซิร์ฟเวอร์

### โฮสต์เจาะทะลุ

`HioPunchHost` ทำหน้าที่ตาม `PunchHost` ของ [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) ให้ bind UDP, พูลพอร์ต, TCP simultaneous open, sleep และ clock ทำให้สตราเตจีเจาะทะลุทำงานบนซ็อกเก็ตจริงได้โดยตรง

`ObfsPunchHost::new(key, dir_client)` ห่อ [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) เพิ่มชั้น ทำให้ทุกสตราเตจีเจาะทะลุทำงานโปร่งใสบนลิงก์ obfuscated; `new_aead256` ใช้คีย์ AES-256-GCM แบบ directional

### Crate ที่เกี่ยวข้อง

- [hio](https://atomgit.com/net3/hio): รันไทม์ async แบบ completion-based ระดับล่างและซ็อกเก็ต
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): state machine ของโปรโตคอลแบบหลายเส้นทาง
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：ลิงก์เชิงนามธรรมและ trait ของบัฟเฟอร์
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): การ obfuscate และห่อ AEAD
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): สตราเตจีเจาะทะลุและการทำงานประสาน

## รายละเอียดการวัดประสิทธิภาพ

${ ./bench/detail.md }
