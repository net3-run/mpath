# Làm nhiễu và giải đa dụng gói tin dựa trên `ihash`

`mpath-obfs` cung cấp làm nhiễu luồng nhẹ nhàng, xác minh tính toàn vẹn tag và định tuyến phiên `O(1)` trên cổng chia sẻ cho truyền đa đường. Khi kết hợp với [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link), có thể trực tiếp bao bọc bất kỳ liên kết bất đồng bộ không sao chép nào.

Giao thức cung cấp hai loại đầu gói cố định: chế độ làm nhiễu luồng `ihash` có kích thước 20 byte (`wire_sid(8) | nonce(8) | tag(4)`), còn chế độ AEAD (`Aes128Gcm` / `Aes256Gcm` / `Aegis128L`) có kích thước 32 byte (kèm tag xác thực 16 byte bổ sung). Cả hai đều hỗ trợ giải đa dụng phiên `O(1)` trên cổng cố định chia sẻ.

## So sánh hiệu năng

${ ./bench/overview.md }

## Cách sử dụng và giao diện

```rust
//! Minh họa đóng gói tại chỗ bằng `ObfsKey`, nhận dạng phiên `O(1)` và giải gói tại chỗ.

use mpath_obfs::{OBFS_HDR_LEN, ObfsKey};

fn main() -> aok::Result<()> {
  let key = ObfsKey::from_uuid([0x42; 16]);
  let payload = b"hello mpath-obfs";

  let mut pkt = vec![0u8; OBFS_HDR_LEN + payload.len()];
  pkt[OBFS_HDR_LEN..].copy_from_slice(payload);

  // Làm nhiễu văn bản thuần tại chỗ và ghi đầu gói làm nhiễu cùng tag xác minh vào 20 byte đầu tiên
  let total = key.seal_in_place(true, 1, &mut pkt, payload.len())?;
  assert_eq!(total, pkt.len());

  // Bộ đa dụng cổng chia sẻ có thể trích xuất định danh phiên ở mức O(1) mà không cần giữ toàn bộ trạng thái phiên
  let peeked_sid = ObfsKey::peek_session_id(&pkt);
  assert_eq!(peeked_sid, Some(key.session_id()));

  // Xác minh tag và khôi phục lát cắt văn bản thuần tại chỗ
  let plain = key.open_in_place(&mut pkt)?;
  assert_eq!(plain, payload);
  Ok(())
}
```

Xem mã nguồn đầy đủ tại [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs/examples/basic.rs).

### `ObfsKey` và định dạng khung

- `ObfsKey::from_uuid(uuid)`: Từ UUID phiên 16 byte, tạo ra ID định tuyến phiên, hạt giống tag và muối số ngẫu nhiên.
- `ObfsKey::peek_session_id(pkt)`: Khôi phục `session_id()` từ đầu gói 20 byte mà không cần giải mã phần tải.
- `seal_in_place` / `seal_into`: Trong chế độ `ihash`, tạo nonce phân biệt hướng, luồng khóa XOR và tag 32 bit; khi `ObfsMode` bật AEAD, còn cung cấp thêm `seal_aead_in_place`, `seal_aead256_in_place` và `seal_aegis_in_place`.
- `open_in_place` / `open_shift`: Xác minh ID phiên và tag 32 bit, sau đó giải làm nhiễu tại chỗ.
- `open_in_place_table`: Ngoài các bước xác minh trên, còn bổ sung bit hướng và bảng chống phát lại cho nhiều người gửi, phù hợp khi phía máy chủ dùng chung một bảng cho các đường di chuyển của cùng một phiên.

### Bộ bao bọc liên kết `ObfsLink`

Triển khai đặc tả `AsyncLink<B>` của [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link):

- Quá trình gửi và nhận được xử lý và xác minh tại chỗ trong `OwnedBuf` do bên gọi cung cấp, không cấp phát thêm bộ đệm trên heap.
- `recv_meta_bytes` giải gói trực tiếp tại chỗ trên `BytesMut`, các phân đoạn GRO dùng chung cùng một khối bộ nhớ nhận; `try_recv_mmsg` sau khi xác minh tại chỗ sẽ giao dữ liệu không di chuyển thông qua `RxMeta::head` và `buf_idx`.
- Thông qua `new_aead`, `new_aead256`, `new_aead256_shared` và `new_aegis`, có thể bật AES-128-GCM, AES-256-GCM có hướng dùng chung khóa luân phiên hoặc AEGIS-128L, đồng thời cung cấp tương ứng `open_aead_in_place`, `open_aead256_in_place` và `open_aegis_in_place`.
- Tất cả các hàm khởi tạo đều mặc định bật xác minh hướng và cửa sổ trượt chống phát lại 2048 bit; bảng chống phát lại tăng dần khi cần từ 8 sender trở lên, bao quát đa đường và fan-out dò lỗ hổng của phía máy chủ. Chỉ tắt bằng `without_replay_guard` khi lớp trên đã thực hiện xác minh tương đương.
- Tất cả các hàm khởi tạo đều dùng `getrandom` để cấp phát một ID người gửi 23 bit riêng biệt cho mỗi liên kết, giúp các đường anh em trong cùng một phiên không dùng chung nonce; `with_tx_ctr` chỉ ghi đè 40 bit thấp của số thứ tự gói, khi hết sẽ trả về `mpath_link::Error::NonceExhausted`.
- Đưa xuyên năng lực gửi hàng loạt `send_many` và Linux GSO ở tầng liên kết dưới.

## Chi tiết đánh giá hiệu năng

${ ./bench/detail.md }
