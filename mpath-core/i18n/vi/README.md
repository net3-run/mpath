# Giao thức truyền thông tin cậy đa đường dẫn

`MpSession` là máy trạng thái truyền thông tin cậy đa đường dẫn không I/O: bên gọi đưa các datagram nhận được cùng `Instant` vào, và lấy ra các datagram chờ gửi. Bắt tay, không gian số thứ tự gói độc lập cho từng đường dẫn, truyền lại có chọn lọc xuyên đường dẫn, lên lịch luồng và điều khiển tắc nghẽn đều được hoàn tất bên trong máy trạng thái.

Trong cùng một phiên, có thể chọn kênh gửi `Control` / `Highspeed` / `Smooth` theo từng luồng; mỗi đường dẫn duy trì hai kênh điều khiển tắc nghẽn là tốc độ cao và mượt; đường dẫn có thể được bổ sung, loại bỏ, tiếp quản tại chỗ và liên kết lại, phục vụ cho đa NIC, di chuyển và chuyển dự phòng.

Lõi không phụ thuộc vào thời gian chạy bất đồng bộ. Định dạng tuyến dùng lại [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec), thuật toán tắc nghẽn dùng lại [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc), trình điều khiển bất đồng bộ xem [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) và [hio](https://atomgit.com/net3/hio).

## Hiệu năng

${ ./bench/overview.md }

## Sử dụng và giao diện

```rust
//! Minh họa thiết lập hai đối tác `MpSession` không runtime trên hàng đợi vòng lặp trong bộ nhớ, và trao đổi dữ liệu.

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // Lấy ra các datagram chờ gửi của vòng này, đưa từng gói cho đối tác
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

  // Máy chủ cài đặt trước cổng cục bộ, máy khách chủ động thêm đường dẫn máy chủ
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // Bắt tay qua lại, cho đến khi cả hai bên chuyển sang Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // Mở luồng có trật tự tốc độ cao, ghi và kết thúc
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // Đẩy đối tác tái tổ hợp, lấy ra khối hoàn chỉnh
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

`new(role, cfg, local_port_li, now)` tạo phiên; `state`, `role`, `conv`, `is_active`, `is_closed`, `peer_caps`, `peer_mtu` truy vấn trạng thái kết nối.

Lớp vào dữ liệu là `on_datagram(path_id, &[u8], now)` và không sao chép `on_datagram_bytes(path_id, Bytes, now)`, giá trị trả về là số byte đã tiêu thụ. Lớp ra dữ liệu là `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`, hoặc dùng `poll_transmit_into` của `TxSink` ghi tại chỗ vào vùng đệm của bên gọi. `next_timer(now)` trả về thời điểm tiếp theo cần đẩy.

Giao diện luồng: `open_stream(class, ordered)` tạo luồng, `queue_send` / `queue_send_or_return` ghi, `finish_stream` kết thúc gửi, `poll_chunk` lấy ra `Chunk { stream, data, fin }`, `set_stream_class` có thể chuyển kênh tại chỗ cho luồng đang hoạt động.

Datagram không tin cậy cấp phiên do `max_datagram_payload`, `queue_datagram` và `poll_datagram` xử lý.

### Quản lý đường dẫn

`add_path` / `add_path_with_caps` / `add_path_with_meta` bổ sung đường dẫn và trả về số hiệu đường dẫn. `add_path_with_meta` chọn MTU ban đầu và ngưỡng dò theo họ địa chỉ: IPv4 bắt đầu từ 1340 byte, ngưỡng 1472, IPv6 bắt đầu từ 1200 byte, ngưỡng 1452, gợi ý khung lớn có thể đến 8972. Có cờ `MAY_FRAGMENT` thì bỏ qua dò tăng; khi hỗ trợ không phân đoạn, `on_path_emsgsize` thu hẹp ngưỡng trên không RTT, sau đó dò tăng theo từng mức và bước dừng sớm. Gói nhỏ bình thường mà gói lớn mất liên tiếp thì xác định lỗ đen, hạ về 1200 rồi dò lại theo khoảng lùi 3, 8, 15, 30 giây.

- `add_path_at` dùng liên kết mới tiếp quản tại chỗ vị trí đã loại bỏ, giữ nguyên trạng thái số thứ tự gói của tuyến.
- `retire_path` / `retire_stale_path` loại bỏ đường dẫn chỉ định hoặc không phản hồi lâu ngày, `free_path_slot_cnt` truy vấn vị trí có thể thu hồi.
- `rebind_path` liên kết lại đối tác sau khi địa chỉ thay đổi, `find_rebind_path` tìm đường dẫn có thể liên kết lại.
- `on_path_lost` đánh dấu đường dẫn thất lạc, `drain_path` đóng sau khi xả hết gói đang truyền.
- `register_peer_addr` / `is_known_peer` duy trì địa chỉ đối tác được chấp nhận, `observed_addr` / `announce_observed_addr` xử lý địa chỉ quan sát NAT.

### Luồng, tắc nghẽn và datagram

`StreamClass` gồm `Control` (tín hiệu và danh mục), `Highspeed` (khối tiền cảnh) và `Smooth` (nền và độ trễ thấp); thứ tự lên lịch là `Control > Highspeed > Smooth`, `Smooth` giữ ngưỡng dưới chống đói. `set_congestion_mode(mode, now)` chuyển chế độ `mpath-cc` cho toàn bộ đường dẫn không tin cậy.

`PathState` gồm `Probe`, `Active`, `Standby`, `Draining`, `Closed`; `is_live` xác định có còn tải được lưu lượng hay không. `CloseReason` phân biệt đóng bình thường, hết giờ, bận, lỗi giao thức, từ chối, không khớp phiên bản và không khớp phiên.

### Quan sát

`stats()` trả về `SessionStats`, bao gồm trạng thái, số phiên, số đường dẫn, số đường dẫn hoạt động, cửa sổ và byte đang truyền, tốc độ giao và tốc độ pacing, `srtt` nhỏ nhất, độ trễ hàng chờ lớn nhất, tỷ lệ mất gói tồi nhất, số gói truyền lại, bộ đệm nhận và hàng gửi.

`path_stat_into(&mut Vec<PathStat>)` điền snapshot từng đường dẫn, trường gồm `link_idx`, `slot`, `state`, `reliable`, `ipv6`, `remote`, `srtt_us`, `loss_ppm`, `cwnd`, `inflight`, `delivered`, `rx_byte`, `mtu`. `path_bind`, `path_mtu`, `path_srtt`, `path_delivered`, `path_rx_byte` cung cấp truy vấn đơn.

### Định dạng tuyến và FEC

Mô-đun `wire` xuất các loại đầu gói 11 byte, khung tổ hợp, `AckFrame` / `SackRange`, `Hello` / `HelloAck`, `CloseReason` và `PacketKind` v.v., có thể cấu trúc hoặc kiểm tra gói tin độc lập với phiên.

Mô-đun `fec` xuất `FecEncoder`, `FecDecoder` và `FecParityFrame`, cung cấp sửa lỗi mã hóa tiền đạo theo nhóm bên ngoài phiên; `fec_group_len` và `fec_parity_cnt` của `MpConfig` kiểm soát tỷ lệ mặc định trong phiên.

### Cấu hình

| Trường                             | Giá trị mặc định | Ý nghĩa                                 |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472      | MTU ban đầu và giới hạn trên            |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB   | Cửa sổ phiên                            |
| `path_max`                         | 32               | Giới hạn đường dẫn                      |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16        | Xác nhận trễ và giảm tần suất ACK       |
| `keepalive` / `idle_timeout`       | 15 s / 60 s      | Giữ hoạt và thời gian nhàn rỗi          |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0            | Nhóm FEC và số gói kiểm tra             |
| `cc`                               | Mặc định         | Cấu hình điều khiển tắc nghẽn đường dẫn |

## Chi tiết đánh giá hiệu năng

${ ./bench/detail.md }
