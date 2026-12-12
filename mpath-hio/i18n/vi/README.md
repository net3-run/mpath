# Lớp thích ứng truyền tải đa đường dựa trên hio

`mpath-hio` nối phiên sans-I/O của [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) với thời gian chạy [hio](https://atomgit.com/net3/hio).

Một tác vụ reactor giữ trạng thái phiên, một số tác vụ gửi/nhận điều khiển các liên kết tầng dưới, phía gọi liên luồng liên lạc với reactor qua handle shard có giới hạn. Crate này chỉ làm thích ứng: pool trang zero-copy, phương tiện UDP/TCP, đa đường dùng chung cổng và host xuyên tường, không cài đặt lại thời gian chạy và lịch trình của hio.

## So sánh hiệu năng

${ ./bench/overview.md }

## Sử dụng và giao diện

```rust
//! Minh họa việc tạo phiên đa đường UDP hai liên kết trên thời gian chạy hio và truyền một luồng.

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // Máy chủ gắn hai liên kết UDP trên cổng 0, chỉ thực sự chiếm cổng sau khi accept
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // Máy khách gắn hai liên kết cùng địa chỉ, và thiết lập hai đường đối xứng bằng địa chỉ thực của máy chủ
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // Mở một luồng nhanh có thứ tự, ngay sau khi gửi thì đóng hướng viết bằng FIN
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
    println!("Nhận {} byte", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

Xem mã nguồn đầy đủ tại [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs).

### `SlabPage` và `LocalSlabPool`

`SlabPage` là trang tái sử dụng từ arena cục bộ luồng, `SLAB_CAP` là 2 KiB. Nó triển khai `mpath_link::OwnedBuf` và dùng con trỏ đầu để ghi không gian dự phòng:

- `clear` / `copy_from` / `try_copy_from`: tái sử dụng cùng một khối bộ nhớ để ghi đè nội dung.
- `reserve_head` / `advance` / `unadvance`: thêm/bỏ đầu tại chỗ trên liên kết, không di chuyển tải.
- `prepare_for_rx` / `prepare_len`: chuẩn bị độ dài và khoảng có thể ghi trước khi nhận.

`LocalSlabPool::new(prealloc)` cấp phát trước arena, `take` lấy trang mặc định, `take_for(cap)` lấy trang nhỏ nhất có thể chứa `cap`, `SlabPage` được trả lại pool ngay khi `Drop`, `trim_idle_rss` trả các trang vật lý về hệ thống khi nhàn rỗi。

### Phương tiện UDP và TCP

`HioUdpLink` bọc một socket UDP đã tối ưu, triển khai `AsyncLink<SlabPage>`:

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`: một socket hoặc pool cổng tuần tự.
- `bind_reuse_port`: dùng chung một cổng cho nhiều worker đa nhân, giao cho kernel phân phát theo luồng.
- Khi khởi tạo, dò GSO và `UDP_GRO` trên Linux; `with_mtu` ghi đè MTU đường đã thông báo.
- `set_ttl` đặt TTL IPv4 hoặc số nhảy IPv6, `set_ecn` bật/tắt đánh dấu ECN ra.

`TcpLink` cung cấp luồng tin cậy được phân khung theo dạng `[u16_be độ dài | tải trọng]`, khai báo `LinkCaps::RELIABLE_STREAM` và hỗ trợ nhận/gửi phân khung thông qua phần đầu dự phòng 2 byte cùng `BytesMut` copy-zero để thích ứng với bộ đệm (ngoài ra còn cung cấp `recv_frame_bytes_mut` để trực tiếp cắt ra khung `BytesMut` có thể kiểm soát). `connect` thiết lập kết nối, `connect_reuse` và `sim_open_reuse` hỗ trợ mở đồng thời TCP, `TcpListener::bind` và `accept` dùng để chấp nhận kết nối. `TcpError` và `TcpResult` tổng hợp các lỗi.

### `HioMpConn` và `HioMpListener`

`HioMpConn` là handle kết nối phiên đơn, reactor tầng dưới tiếp tục chạy cho đến khi đóng:

- `connect(link_li, peer_addr_li, cfg)`: máy khách gọi, đường được thiết lập thành cặp theo `(link, peer_addr)`.
- `listen(link_li, cfg)`: máy chủ tạo phiên trên liên kết đã gắn.
- `from_punched(role, path_li, cfg)`: dùng trực tiếp `PunchedPath` từ xuyên tường, giữ tương ứng một-một giữa cục bộ và phía xa.
- `handle()`: lấy `&MpShardHandle` của worker liên nhân.
- `local_addr_li()`: địa chỉ gắn của liên kết tầng dưới.
- `path_adder()` / `add_punched_path` / `add_punched_path_li`: thêm đường nóng vào phiên đang chạy.
- `path_delivered_li()` / `path_rx_byte_li()`: tích lũy byte acked / RX theo từng đường.
- `telemetry()`: handle đọc telemetry không giữ sở hữu.
- `into_handle()`: tiêu thụ handle, lấy `MpShardHandle` để di chuyển liên luồng.

`HioMpListener::plan(addr, port_cnt, cfg)` chỉ ghi kế hoạch gắn, khi `accept` thì gắn cổng bên trong thời gian chạy hio và trả về `HioMpConn<HioUdpLink>` phía máy chủ; `plan_addr_li` cho phép tái sử dụng địa chỉ chỉ định.

### Handle phiên dùng chung `MpSessionHandle`

Cả `HioMpConn` và `MuxSessionHandle` đều tái sử dụng `MpSessionHandle` qua `Deref`, các phương thức luồng, dữ báo, bắt tay và thống kê chỉ triển khai một lần:

- `open_stream` / `send` / `recv`: luồng đáng tin cậy.
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`: dữ báo không đáng tin cậy.
- `close`: đóng êm.
- `wait_established` / `is_established`: chờ hoặc kiểm tra hoàn tất bắt tay.
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`: thống kê và ảnh chụp đường.
- `handle()`: lấy `MpShardHandle`.

### `MpShardHandle`

Handle có giới hạn giữa coroutine liên nhân và reactor, hỗ trợ `send` / `recv` / `try_send` / `try_recv`, `open_stream`, `set_stream_class`, `switch_cc`, gửi/nhận dữ báo và `close`. Nó tránh mang trạng thái phiên `Rc<RefCell<_>>` ra khỏi luồng reactor.

### `HioMpMux` và `MuxSessionHandle`

`HioMpMux` tái sử dụng cổng UDP dùng chung và một cổng TCP nghe theo ID phiên mã hóa:

- `new(udp_li, tcp_listener_li)`: khởi tạo bộ đa đường đơn luồng.
- `register(key, cfg)`: đăng ký phiên với `ObfsKey`, trả về `MuxSessionHandle`.
- `attach_udp_link` / `attach_tcp_link`: gắn phương tiện roaming hoặc dự phòng vào phiên có sẵn.
- `unregister`, `has_session`, `session_cnt`, `udp_addr_li`, `udp_port_li`, `tcp_port_li`: truy vấn mặt quản trị.
- `send_punch`: gửi gói thăm dò xuyên tường đã mã hóa từ socket UDP dùng chung.
- `dial_mux_tcp`: gọi đến cổng TCP nghe dùng chung phía đối và hoàn tất xác thực.

`MuxSessionHandle` là handle phiên đơn đã đăng ký trong `HioMpMux`:

- `session_id()`: số phiên đăng ký.
- `path_cnt()`: số đường hiện tại đã đăng ký qua bộ đa đường.
- Các phương thức luồng, dữ báo, bắt tay và thống kê còn lại tái sử dụng `MpSessionHandle` qua `Deref`.

`mux_driver_cfg`, `mux_runtime_builder` và `tcp_rx_cap` cung cấp cấu hình khuyến nghị phía máy chủ.

### Host xuyên tường

`HioPunchHost` triển khai `PunchHost` của [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch), cung cấp gắn UDP, pool cổng, TCP mở đồng thời, ngủ và đồng hồ, cho phép chiến lược xuyên tường chạy trực tiếp trên socket thực.

`ObfsPunchHost::new(key, dir_client)` bọc thêm một lớp [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) bên trên, cho mọi chiến lược xuyên tường hoạt động trong suốt trên liên kết mã hóa; `new_aead256` dùng khóa AES-256-GCM có hướng.

### Crate liên quan

- [hio](https://atomgit.com/net3/hio): thời gian chạy bất đồng bộ kiểu hoàn thành và socket tầng dưới.
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core): máy trạng thái giao thức đa đường.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): trừu tượng liên kết và trait đệm.
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs): mã hóa và bọc AEAD.
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch): chiến lược xuyên tường và phối hợp.

## Chi tiết đánh giá hiệu năng

${ ./bench/detail.md }
