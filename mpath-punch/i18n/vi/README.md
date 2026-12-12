# Điều phối đục lỗ NAT độc lập với thời gian chạy

`mpath-punch` chịu trách nhiệm kết thông hai đường hầm sau NAT: trao đổi loại NAT và địa chỉ ứng viên của hai bên, chọn chiến lược kết nối trực tiếp, hình nón, đối xứng hoặc chuyển tiếp, và sau khi thăm dò thành công sẽ trả về đường hầm có thể giao trực tiếp cho phiên; khi UDP không khả dụng, có thể chuyển sang mở đồng thời TCP.

Bản thân crate không can thiệp vào socket và đồng hồ, toàn bộ I/O đều qua `PunchHost`, toàn bộ tín hiệu đều được đưa vào qua `PunchSignal`, do đó cùng một bộ chiến lược có thể chạy trên [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) trong môi trường `hio` thực, cũng có thể chạy trong trình mô phỏng xác định [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim).

## Sử dụng và giao diện

```rust
//! Minh họa cách chọn chiến lược đục lỗ dựa trên loại NAT của hai bên, và xác minh gói tin thăm dò đục lỗ.

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // NAT hình nón dùng dự đoán cổng phía đối xứng khi đối diện với NAT đối xứng có thể dự đoán
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // Gói thăm dò cố định 32 byte, kèm magic và kiểm tra CRC32
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // Phía đối diện phản hồi Pong bằng nonce của chính nó
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

Mã nguồn đầy đủ xem tại [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs).

### Chọn chiến lược

`select_punch_method(local, remote)` gộp `NatType` của hai bên thành `UdpNatClass` (`Open`, `Cone`, `EasySym`, `HardSym`, `Unknown`), sau đó tra bảng quyết định để nhận `PunchMethod`:

- `Direct`: cả hai bên đều ở mạng công, kết nối trực tiếp.
- `Cone`: một trong hai bên là Open hoặc cả hai đều là hình nón.
- `SymToCone`: tổ hợp giữa hình nón và đối xứng.
- `BothEasySym`: cả hai bên đều là NAT đối xứng có bước nhảy có thể dự đoán.
- `TcpSimOpen`: bên gọi sẽ chọn `TcpPuncher` riêng khi đường hầm UDP không khả dụng, bảng quyết định không trả về phương án này.
- `RelayOnly`: một bên không xác định hoặc đối xứng cứng, chỉ có thể đi qua chuyển tiếp.

### `PunchProfile` và địa chỉ ứng viên

`PunchProfile` mang theo `nat`, bước nhảy dự đoán `stride`, `nonce` dùng để phân giải xung đột, và tối đa `MAX_CANDIDATE_CNT` đối tượng `Candidate`. `Candidate` bao gồm `LinkAddr`, độ ưu tiên và cờ chỉ địa chỉ phản xạ. Triển khai `Encode` / `Decode`, có thể nhúng trực tiếp vào phần tải của thông điệp điều khiển.

### `PunchPacket`

Gói thăm dò cố định 32 byte, sau magic và phiên bản lần lượt là `kind` (`Ping` / `Pong`), `flag`, `session_token`, `sender_nonce`, `seq`, 4 byte cuối là CRC32.

- `ping(session_token, sender_nonce, seq)` tạo gói thăm dò.
- `pong(local_nonce)` tạo gói phản hồi.
- `encode_to(buf)` ghi dữ liệu và trả về độ dài.
- `decode_verify(pkt)` xác minh độ dài, magic, phiên bản và CRC32.

### `PunchCoordinator`

Điều phối toàn bộ quy trình đục lỗ một lần:

- `negotiate(signal, local, req_id)` trao đổi `PunchProfile`, so giá trị `nonce` để xác định `GlareRole`, đồng thời trả về profile phía xa, phương pháp và vai trò đã chọn.
- `run_strategy(peer_key, role, ctx, strategy)` thực thi chiến lược dưới sự bảo vệ của cơ chế lùi bước, danh sách đen và khóa loại trừ đục lỗ đối xứng, trả về `Vec<PunchedPath>`.

`resolve_glare` là cơ chế phán quyết khởi phát đồng thời mang tính xác định. `PunchBackoff` lùi bước theo hàm mũ dựa trên số lần thất bại, `PunchBlacklist` tạm thời cấm kết nối với phía đối phương sau chuỗi thất bại liên tiếp, `SymPunchLock` đảm bảo mỗi thời điểm chỉ chạy một phiên đục lỗ đối xứng nặng duy nhất.

### Chiến lược tích hợp sẵn

- `ConePuncher`: sau khi trao đổi địa chỉ ứng viên, gửi thăm dò hai chiều, phù hợp với NAT hình nón.
- `SymPuncher`: `sym_to_cone()` dùng cho trường hợp NAT hình nón gặp NAT đối xứng, `both_easy_sym()` dùng khi cả hai phía đều là NAT đối xứng có thể dự đoán; bên trong sử dụng `PortSpray` để phun thử quanh cổng dự đoán.
- `TcpPuncher`: tái sử dụng cùng một cổng cục bộ để mở đồng thời TCP và xác minh kết nối.

Tất cả đều triển khai `PunchStrategy`, cung cấp `method`, `signal_range`, `initiate` và `respond`, được `PunchCoordinator` gọi.

### `PunchHost` và `PunchSignal`

`PunchHost` trừu tượng hóa I/O và đồng hồ: cấp phát/giải phóng bộ đệm, liên kết UDP, liên kết nhóm cổng, mở đồng thời TCP, ngủ, lấy thời gian hiện tại, địa chỉ phản xạ và cài đặt TTL. Triển khai thực tế xem `HioPunchHost` và `ObfsPunchHost` trong `mpath-hio`, triển khai mô phỏng xem `SimPunchHost`.

`PunchSignal` chỉ yêu cầu gửi và nhận `ControlMsg`. `CtlPunchSignal` có thể thích ứng bất kỳ `mpath_ctl::ControlChannel` nào thành kênh tín hiệu.

### Các crate liên quan

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat): loại NAT và bước nhảy.
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl): thông điệp điều khiển và kênh tín hiệu.
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link): trừu tượng hóa liên kết và địa chỉ.
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：Host socket thực。
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：Host xác định và mô phỏng NAT。
