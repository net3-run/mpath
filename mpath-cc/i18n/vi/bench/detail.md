Thời gian đánh giá: 2026-12-01; Apple M2 Max (12 nhân, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Thời gian theo chế độ

Đơn vị trong bảng là `ns/op`, càng nhỏ càng tốt.

| Chế độ    | Trung bình |
| --------- | ---: |
| Highspeed |       83.1 |
| Smooth    |       54.5 |
| Balanced  |       45.2 |

### Phương pháp đánh giá

Mỗi chế độ trước tiên dùng 200 gói, RTT 40 ms, tải 1200 byte để làm nóng đến trạng thái ổn định, sau đó đo một lần ACK, một lần `decision` và một lần `on_sent_at`. Ba chế độ dùng chung cùng một bộ đầu vào, tránh sai lệch do trạng thái đường dẫn và thứ tự mẫu gây ra.

### Tái lập

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
