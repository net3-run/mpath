# Mã hóa/giải mã nhị phân gọn nhẹ

`mpath-codec` cung cấp các toán tử mã hóa/giải mã big-endian viết tay cho giao thức truyền tải: số nguyên độ dài cố định, số nguyên dài biến đổi LEB128 chuẩn, số nguyên dài biến đổi tiền tố hai bit RFC 9000 QUIC, cùng `Reader` hỗ trợ lát cắt zero-copy.

Gắn kết kiểu tùy chỉnh qua trait `Encode` / `Decode`, không phụ thuộc khung chuỗi hóa, cũng không cấp phát bộ đệm trung gian.

## Cách sử dụng và giao diện

```rust
//! Demo mã hóa/giải mã vòng qua Writer/Reader và số nguyên dài biến đổi QUIC.

use mpath_codec::{Decode, Encode, Reader, Writer, varint};

fn main() -> mpath_codec::Result<()> {
  // Ghi số nguyên dài biến đổi LEB128 chuẩn và chuỗi
  let mut buf = [0u8; 32];
  let len = {
    let mut w = Writer::new(&mut buf);
    w.varint(42)?;
    "mpath".encode(&mut w)?;
    w.position()
  };

  // Đọc lại từ cùng bộ đệm với zero-copy
  let mut r = Reader::new(&buf[..len]);
  assert_eq!(r.varint()?, 42);
  assert_eq!(<&str>::decode(&mut r)?, "mpath");
  assert!(r.is_empty());

  // Số nguyên dài biến đổi tiền tố hai bit RFC 9000 QUIC
  let mut qbuf = [0u8; 8];
  let qlen = varint::encode_quic(16_383, &mut qbuf)?;
  assert_eq!(qlen, varint::quic_len(16_383));
  assert_eq!(varint::decode_quic(&qbuf[..qlen])?, (16_383, qlen));
  Ok(())
}
```

### `Encode` và `Decode`

`Encode::encode(&self, w: &mut Writer)` ghi vào bộ đệm của bên gọi; `Decode::decode(&mut Reader)` đọc từ lát cắt.

Đã thực hiện cho số nguyên độ dài cố định, `bool`, `&str` / `String`, `&[u8]` / `Vec<u8>`, `[u8; N]`, `Option<T>` và bộ đôi. Chuỗi byte và chuỗi có chiều dài LEB128 đặt trước; `Option` đánh dấu bằng `0` / `1`; số nguyên luôn big-endian.

`decode_exact` giải mã toàn bộ lát cắt và từ chối byte thặng dư. Khi kích hoạt đặc tính `bytes`, hỗ trợ thêm `Bytes`.

### `Writer` và `Reader`

`Writer::new(&mut [u8])` ghi từ bộ đệm cố định, vượt giới hạn trả về `BufferFull`; `position` / `rewind` dùng để điền ngược hoặc ghi lại, `fill_u32_be` cho phép ghi bổ sung chiều dài tại vị trí dự phòng. `finish` trả về lát cắt đã ghi.

`Reader::new(&[u8])` đọc zero-copy. `take(n)` trả về lát cắt vay, `take_rest` lấy phần còn lại, `array::<N>()` sao chép mảng độ dài cố định, `skip` tiến tới. `position` / `remaining` / `is_empty` dùng để kiểm tra ranh giới.

### Số nguyên dài biến đổi

`varint::encoded_len` tính số byte LEB128; `Writer::varint` và `Reader::varint` ghi/đọc, giải mã từ chối mã hóa không phải ngắn nhất.

`varint::encode_quic` / `decode_quic` xử lý định dạng tiền tố chiều dài hai bit của RFC 9000, `quic_len` trả về số byte cần (1, 2, 4 hoặc 8), `QUIC_MAX` là giá trị tối đa.

### Hàm phụ trợ

- `encode_vec` / `decode_vec`: mã hóa/giải mã vector có tiền tố, không giới hạn số lượng; dung lượng giải mã bị ràng buộc bởi số byte còn lại.
- `encode_slice` / `decode_vec_bounded`: dành cho kịch bản cần giới hạn trên tường minh, giải mã đồng thời bị ràng buộc bởi `max_len` và số byte còn lại.
- `encode_to_vec`: ghi vào bộ đệm mới cấp phát, tự động nhân đôi khi gặp `BufferFull`.
- `encode_u32_framed`: ghi một lần theo định dạng `[u32_be độ dài | payload]`.
- `encode_vec_uninit`: ghi trực tiếp vào vùng dung lượng chưa khởi tạo, tránh điền zero.
