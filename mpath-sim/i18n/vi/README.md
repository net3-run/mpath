# Mạng xác định và trình giả lập NAT

`mpath-sim` cho phép các giao thức đa đường chạy hoàn toàn trong bộ nhớ: đồng hồ ảo tiến triển theo các sự kiện rời rạc, cổng NAT 9 trạng thái quyết định ánh xạ và lọc, các liên kết áp đặt độ trễ, mất gói và giới hạn tốc độ theo cấu hình; cùng một đoạn mã có thể hoàn thành kịch bản WAN kéo dài hàng phút chỉ trong vài mili giây, với kết quả có thể tái hiện được.

Nó không gắn vào card mạng thật cũng không phụ thuộc môi trường chạy bất đồng bộ, mà thông qua `SimWorld` cung cấp các nút, socket, liên kết và máy chủ đục lỗ để bài kiểm tra đơn vị và kiểm tra hồi quy điều khiển trực tiếp.

## Sử dụng và giao diện

```rust
//! Minh họa cách hoàn tất bắt tay và truyền một luồng trong mạng ảo xác định.

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // Hạt giống cố định giúp mất gói, dao động và thời gian hoàn toàn có thể tái hiện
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

  // Gắn socket ảo và lấy địa chỉ công khai của phía máy chủ
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Mỗi lần tiến 2 ms thời gian ảo cho đến khi cả hai bên hoàn tất bắt tay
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

  // Gửi một luồng và đọc ở phía đối diện, cuối cùng kết thúc bằng FIN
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
  println!("Thời gian ảo {:?} đã nhận được {} byte", world.elapsed(), got.len());
  Ok(())
}
```

Xem mã đầy đủ tại [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs).

### `SimWorld`

`SimWorld::new(seed)` tạo handle thế giới có thể nhân bản; cùng hạt giống và chuỗi thao tác sẽ cho kết quả giống hệt.

- `add_node` / `add_node_with_nat`: thêm nút và hành vi NAT, trả về ID nút.
- `bind_socket` / `bind_socket_with_mtu`: gắn socket UDP hoặc TCP ảo trên nút.
- `node_pub_addr`: lấy địa chỉ công khai của nút sau khi NAT ánh xạ.
- `set_node_profile` / `set_socket_profile`: thay thế tham số liên kết.
- `set_blackout` / `set_socket_blackout`: mô phỏng gián đoạn liên kết.
- `rebind_nat`: khiến nút đổi IP công khai, dùng cho kịch bản di chuyển.
- `node_stat`: đọc số liệu tích lũy gửi/nhận, mất gói và đếm ECN.
- `now` / `elapsed` / `advance_by` / `step`: tiến thời gian ảo.
- `enable_pcap` / `take_pcap`, `enable_trace` / `take_trace`: bắt gói và ghi dấu vết đầu gói.

### `LinkProfile`

Mô tả đặc tính vật lý và nhà mạng của một liên kết một chiều; giá trị mặc định là một liên kết sạch 20 ms:

- `prop_delay`, `jitter`: độ trễ truyền và dao động đều.
- `bw_bps`, `queue_byte_cap`: băng thông nút thắt cổ chai DropTail và giới hạn hàng đợi.
- `policer_bps`, `policer_burst_byte`, `policer_peak_bps`, `policer_peak_burst_byte`, `policer_ecn`: bucket token một tốc độ hoặc hai tốc độ, có thể loại gói hoặc đánh dấu ECN.
- `loss_ppm`, `ge_enter_ppm`, `ge_stay_ppm`: mất gói độc lập và mất gói theo đợt Gilbert-Elliott.
- `reorder_ppm`, `reorder_delay`, `heavy_tail_ppm`, `heavy_tail_delay`: xáo trộn thứ tự và các đỉnh trễ đuôi nặng.
- `ack_compress_span`: gộp các ACK nhỏ.
- `blackout`, `block_udp`, `mtu`: ngắt liên kết, chỉ chặn UDP, lỗ đen MTU đường đi.
- `codel_target`, `codel_interval`, `codel_ecn`: quản lý hàng đợi chủ động CoDel.
- `tcp_rto`: thời gian chờ truyền lại sau khi mất đoạn trên phương tiện TCP đáng tin cậy.

`SimLinkStat` tổng hợp số byte/gói gửi và nhận theo mỗi hướng, cùng các nguyên nhân mất gói: ngẫu nhiên, hàng đợi, bucket token, NAT, MTU, CoDel, lỗ đen; số lần đánh dấu ECN và đếm truyền lại TCP.

### `SimNat`

`SimNat` là cổng trạng thái thật định tuyến theo `NatType`: duy trì ánh xạ không phụ thuộc điểm cuối cho NAT hình nón, cấp cổng theo bộ tứ đích cho NAT đối xứng, đồng thời thực hiện lọc vào không phụ thuộc điểm cuối, phụ thuộc địa chỉ và phụ thuộc cổng tương ứng. `with_port_range` có thể thu hẹp hoặc nới rộng không gian cổng ánh xạ để tạo kịch bản đối xứng cứng.

### Điều khiển phiên

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`: tiến gửi/nhận và bộ hẹn giờ của một cặp phiên.
- `drive_flow_li(world, flow_li, step)`: đồng thời tiến nhiều nhóm `SimFlow` dùng chung một nút nút thắt cổ chai.
- `run_pair(world, future_a, future_b, max_sim_dur)`: thăm dò đồng thời hai future trên thời gian ảo, phù hợp cho các quy trình bất đồng bộ như đục lỗ.

### Đục lỗ và chuyển tiếp

`world.host(node_id)` trả về `SimPunchHost`, triển khai `mpath_punch::PunchHost`, cho phép chiến lược đục lỗ thật chạy trên nút mô phỏng. `SimControlPair::new(world, ep_a, ep_b, one_way)` tạo một cặp kênh điều khiển có độ trễ truyền, đồng thời triển khai `ControlChannel` và `PunchSignal`.

`RelayLink::new(inner, relay_addr, peer_addr, channel)` thêm đầu 4 byte `ChannelData` vào bất kỳ liên kết nào, dùng kênh để đa dụng lưu lượng chuyển tiếp; `RelayQueue::push_drop_oldest` và `PushOutcome` cung cấp hàng đợi có giới hạn cùng chính sách loại bỏ, `ChannelDataHdr` chịu trách nhiệm mã hóa/giải mã đầu.

### Bắt gói và dấu vết

`PcapWriter` có thể ghi ra định dạng libpcap để kiểm tra bằng Wireshark; `SimPacketTrace` ghi lại nút, loại gói, số thứ tự và độ dài của từng gói đã gửi, dùng để xác minh chi phí và tỷ lệ FEC.

### Các crate liên quan

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): phiên sans-I/O đang được kiểm tra.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): trừu tượng hóa liên kết và bộ đệm.
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): định nghĩa kiểu NAT.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): chạy chiến lược xuyên NAT trên host mô phỏng.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio): triển khai cùng phiên trên runtime thực tế.
