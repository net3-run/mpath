Thời gian đánh giá: 2026-12-01; Apple M2 Max (12 lõi, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Phân tích VT

Đơn vị trong bảng là `MiB/s`, càng lớn càng tốt; đầu vào đều là một khung hình của màn hình 200×60.

| Tải lượng                               | Thông lượng |
| --------------------------- | -----: |
| SGR lặp lại                             |      1039.1 |
| ASCII thuần                             |       700.3 |
| ANSI/UTF-8 hỗn hợp                      |       673.0 |
| Cuộn màn hình liên tục                  |       507.5 |
| CJK thuần                               |       315.8 |
| CJK hỗn hợp                             |       206.3 |
| ANSI/UTF-8 hỗn hợp (giữ ảnh chụp nhanh) |       662.9 |

### Diff và render

Đơn vị trong bảng là `µs`, càng nhỏ càng tốt.

| Thao tác                                 | Trung bình |
| ------------------------ | ----: |
| Mã hóa diff                              |      19.67 |
| Mã hóa diff (ghi vào bộ đệm tái sử dụng) |      19.90 |
| Diff khứ hồi                             |      51.40 |
| Giải mã diff                             |      30.39 |
| Render ANSI                              |      27.46 |
| Mã hóa diff một ô                        |      0.419 |
| Render ANSI một ô                        |      0.427 |
| Mã hóa diff khi cuộn                     |      1.383 |
| Render ANSI khi cuộn                     |      1.202 |

### Dự đoán và đồng bộ trạng thái

Đơn vị dự đoán trong bảng là `ns`, các đơn vị còn lại là `µs`.

| Bài đo chuẩn                      | Trung bình |
| ---------------------- | ----: |
| Dự đoán phím nhấn                 |       44.2 |
| Mã hóa diff từ điển SSP           |      47.91 |
| Tái lắp mảnh SSP đảo thứ tự 280 B |      88.01 |

### Phương pháp đánh giá

Phân tích VT được đo bằng cách nạp lặp lại các khung hình 200×60 được tạo trước, bao gồm ASCII thuần, CJK, SGR và cuộn màn hình liên tục; diff và render được đo riêng trên ghi đè toàn màn hình và ghi đè một ô; phần dự đoán đo một lần đưa phím nhấn vào hàng đợi và echo cục bộ; phần phân mảnh SSP đo nén 40 khung hình và tái lắp 280 byte theo thứ tự đảo ngược.

### Tái lập

```sh
cargo bench -p bbb-term --bench term_hotpath
```
