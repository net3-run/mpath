# Liên kết datagram không phụ thuộc runtime

Định nghĩa cho lớp truyền tải một mô hình liên kết tách rời khỏi việc triển khai socket: `LinkAddr` / `LinkMeta` mô tả địa chỉ, MTU và khả năng, `AsyncLink` / `OwnedBuf` mô tả việc gửi nhận bất đồng bộ theo kiểu trả lại quyền sở hữu.

Công cụ đa đường chọn liên kết theo `LinkAddr`, quyết định xử lý theo lô, GSO, ECN và thăm dò MTU theo `LinkCaps`, mà không cần biết lớp dưới là UDP, TCP, chuyển tiếp hay vòng lặp bộ nhớ.

Định dạng đường truyền được triển khai bởi [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec); trình điều khiển bất đồng bộ có thể kết nối với [hio](https://atomgit.com/net3/hio).

## Sử dụng và giao diện

```rust
//! Minh họa việc xây dựng và mã hóa-giải mã hai chiều `LinkAddr` và `LinkMeta`.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // Sau khi mã hóa, giải mã từ cùng một vùng đệm, địa chỉ phải được khôi phục hoàn toàn
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // Khi liên kết, điền thông tin siêu tĩnh một lần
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

### `LinkAddr` và `LinkMeta`

`LinkAddr` dùng bố cục thống nhất để biểu diễn nhiều loại địa chỉ liên kết: `kind`, `port_hint`, 16 byte `ip` (IPv4 được lưu dưới dạng `::ffff:a.b.c.d`) và `scope_id`, được mã hóa với độ dài cố định là `ADDR_WIRE_LEN` byte.

`unspec(kind)` tạo địa chỉ giữ chỗ; `loopback_v4(port)` xây dựng địa chỉ liên kết vòng lặp IPv4 `127.0.0.1`, dùng cho kiểm thử và đo chuẩn vòng lặp; `from_socket_addr` / `from_tcp_addr` xây dựng từ `SocketAddr`; `to_socket_addr` chỉ trả về kết quả với địa chỉ UDP/TCP; `is_v4_mapped` xác định tiền tố ánh xạ IPv4.

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` xác định địa chỉ có thể định tuyến toàn cầu hay không, loại trừ dải mạng riêng, CGNAT, Fake-IP, vòng lặp, liên kết cục bộ và địa chỉ tài liệu; `mpath-pubip` và `mpath-doh` dùng lại bộ kiểm tra này.

`LinkMeta` là mô tả không đổi sau khi liên kết: số hiệu liên kết `id`, loại `kind`, khả năng `caps`, giới hạn tối đa một gói `mtu`, số phân đoạn tối đa GSO `gso_max_seg` và địa chỉ cục bộ `local`.

### Mã hóa-giải mã IP tùy chọn

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` dùng 1 byte đánh dấu họ (`0` / `4` / `6`) + địa chỉ 4/16 byte để mã hóa điểm cuối IPv4/IPv6 tùy chọn, dùng lại cho thông điệp mặt phẳng điều khiển của `bbb` và `msync`.

### `LinkKind` và `LinkCaps`

`LinkKind` bao gồm `UdpV4` / `UdpV6` / `UdpDual`, `TcpV4` / `TcpV6` / `TcpDual`, `Relay`, `Overlay`, `InMemory` và `Custom`; `is_udp` / `is_tcp` / `is_socket` dùng để phân nhánh.

`LinkCaps` là các bit khả năng `u16`:

- `BATCH_SEND` / `BATCH_RECV`: gửi nhận theo lô.
- `GSO` / `GRO`: giải tải phân đoạn khi gửi và tổng hợp khi nhận.
- `ECN`: có thể đọc ghi cờ ECN.
- `IPV6`: liên kết IPv6.
- `LOCAL_ONLY`: chỉ khả dụng trên máy cục bộ.
- `RELIABLE_STREAM`: phương tiện luồng tin cậy có thứ tự, bỏ qua truyền lại cấp gói và kiểm soát tắc nghẽn.
- `MULTIPLEX_RELAY`: định dạng khung đa hợp chuyển tiếp.
- `MAY_FRAGMENT`: không thể đảm bảo không phân mảnh, bỏ qua thăm dò MTU lên trên.

### `RxMeta`

Thông tin siêu hoàn tất nhận: `len` số byte hợp lệ, `src` địa chỉ đối phương, `gso_seg` số phân đoạn tổng hợp, `ecn` bit ECN, `head` độ lệch bắt đầu dữ liệu thuần và `buf_idx` chỉ số khe. `plain` tạo giá trị mặc định không có thông tin giải tải.

### `AsyncLink` và `OwnedBuf`

`OwnedBuf` là trừu tượng quyền sở hữu vùng đệm được cấp phát theo nhóm: `as_slice` / `as_mut_slice`, `clear`, `copy_from`, `try_copy_from` (trả về `false` nếu dung lượng không đủ), `truncate`, `capacity`, và tùy chọn `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`. `Vec<u8>` đã triển khai đặc trưng này.

`AsyncLink<B: OwnedBuf>` không phụ thuộc runtime, future trả về không có ràng buộc `Send`:

- `meta`: trả về `&LinkMeta`.
- `send_to(dst, buf)` / `recv_from(buf)`: sau khi gửi nhận, trả lại vùng đệm, trả về `(kết quả, buf)`.
- `recv_meta_from(buf)`: kèm theo `RxMeta`; `recv_meta_bytes` nhận trực tiếp vào `BytesMut`, backend không hỗ trợ trả về `Unsupported`.
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`: đường nhanh không chặn, `None` biểu thị `WouldBlock` hoặc không hỗ trợ.
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`: dành trước phần đầu, đóng gói tại chỗ và gửi vùng đệm đã chuẩn bị sẵn.
