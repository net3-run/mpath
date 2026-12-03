# Máy trạng thái terminal, đồng bộ trạng thái và dự đoán cục bộ

`bbb-term` là động cơ terminal không runtime, không I/O bên ngoài, gồm bộ phân tích VT500/xterm/OSC, thuật toán khác biệt màn hình, giao thức đồng bộ trạng thái (SSP) và dự đoán phím thích ứng, sử dụng [autozstd](https://crates.io/crates/autozstd) và [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) để thực hiện nén và mã hóa.

Máy chủ phân tích đầu ra terminal thành lưới trạng thái, chỉ truyền snapshot khác biệt màn hình; client vẫn hội tụ về khung hình nhất quán trong điều kiện mất gói, roaming hoặc mạng độ trễ cao.

## Hiệu năng

${ ./bench/overview.md }

## Sử dụng và giao diện

```rust
//! Minh họa `SspHost`, đồng bộ phân mảnh đến `SspClient`, khác biệt màn hình và dự đoán đầu vào cục bộ.

use std::time::{Duration, Instant};

use bbb_term::{
  PredictMode, PredictionEngine, Screen, SspClient, SspHost, decode_apply_diff, encode_diff_to_vec,
  render_ansi,
};
use mpath_codec::Reader;

fn main() -> aok::Result<()> {
  let start = Instant::now();
  let mut host = SspHost::new(80, 24);
  let mut client = SspClient::new(80, 24);
  let mut pred = PredictionEngine::new(PredictMode::Adaptive);
  pred.update_srtt(Duration::from_millis(60));

  // Client xếp hàng các phím, đồng thời ngay lập tức thực hiện dự đoán thích ứng hiển thị cục bộ trên lớp hình ảnh
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // PTY phía xa hồi hiển thị ký tự, đóng gói các phân mảnh trạng thái SSP đã nén
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // Client tái hợp các phân mảnh trạng thái và hội tụ các dự đoán cục bộ đã xác nhận
  let mut latest_ack = 0;
  for pkt in frag_li {
    if let Some(upd) = client.on_wire_fragment(&pkt)? {
      latest_ack = upd.echo_ack;
    }
  }
  pred.cull(
    client.screen(),
    latest_ack,
    start + Duration::from_millis(30),
  );

  // Mã hóa khung trạng thái tăng dần và phát lại cục bộ, sau đó tạo chuỗi điều khiển ANSI để làm mới terminal
  let mut wire = Vec::new();
  encode_diff_to_vec(Some(&prev), client.screen(), &mut wire)?;
  let mut synced = prev.clone();
  decode_apply_diff(&mut synced, &mut Reader::new(&wire))?;

  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &synced, &mut ansi);
  assert!(!ansi.is_empty());
  Ok(())
}
```

### Phân tích terminal và lưới màn hình

- `VtParser::feed`: quét các đoạn in được liên tục ASCII cùng chuỗi CSI / OSC / SGR / DECRQM / giao thức bàn phím Kitty / `DECSCUSR` và cập nhật `Screen`; xử lý bộ ký tự tab DEC, chế độ chèn `IRM`, vị trí tab tùy chỉnh, kẹp biên `CUU`/`CUD` trong vùng cuộn, cùng các chế độ `?5` đảo hiển thị, `?1007` màn hình cuộn xen kẽ, `?1048` lưu con trỏ.
- `Screen`: duy trì bộ nhớ đệm chính/phụ và vùng cuộn; mỗi ô `Cell` cố định 8 byte, màu sắc lưu trong `StyleTable` chia sẻ theo màn hình, màn hình 200×60 chiếm khoảng 96 KiB.
- Cụm grapheme: dấu phụ ghép, `U+200D` nối không độ rộng, `U+FE0F` bộ chọn biến thể và cờ khu vực được giữ nguyên vẹn trong phân tích, tính khác biệt và render ANSI; dòng văn bản thuần không cấp phát thêm bộ nhớ.

### Khác biệt trạng thái và render chuỗi terminal

- `encode_diff_to_vec` / `decode_apply_diff`: mã hóa/giải mã khung tăng dần theo vùng bẩn cấp dòng và gợi ý cuộn tối thiểu.
- `render_ansi`: ghi trực tiếp vào `Vec<u8>`, chỉ xuất định vị con trỏ tối thiểu, chuyển màu, xóa cục bộ và chuỗi `REP` lặp ký tự; đảo hiển thị `DECSCNM` và màn hình cuộn xen kẽ `?1007` được đồng bộ đến terminal bên ngoài khi chế độ thay đổi.

### Giao thức đồng bộ trạng thái và dự đoán đầu vào

- `SspHost` / `SspClient`: cung cấp cửa sổ gộp 8 ms, phân mảnh khung truyền lại theo tốc độ đường truyền, hội tụ xác nhận và đồng bộ kích thước terminal; trong giai đoạn đầu ra đồng bộ `DEC 2026` gộp toàn khung, sau khi mất khung ưu tiên gửi lại từ snapshot đã xác nhận.
- `PredictionEngine`: hỗ trợ bốn chế độ `Adaptive`, `Always`, `Never`, `Experimental`. Chèn nội dòng và backspace dịch chuyển toàn bộ chữ sau con trỏ sang phải hoặc sang trái; các dòng chứa ký tự rộng và cụm grapheme bị suy giảm thành ghi đè; ký tự mới kế thừa kiểu ô bên trái, sau khi máy chủ xác nhận mới lan truyền kiểu thực. Sai khớp chỉ vô hiệu hóa thế hệ dự đoán đó và các thế hệ muộn hơn; các trường hợp không hồi hiển thị như ô mật khẩu không bao giờ được xác nhận; không đóng dự đoán trước khi xác nhận (hysteresis), khi chờ xác nhận quá lâu dùng gạch dưới để báo hiệu tắc nghẽn. `StatusBanner` có thể render thanh thông báo kết nối lại và mạng yếu.

## Chi tiết đánh giá hiệu năng

${ ./bench/detail.md }
