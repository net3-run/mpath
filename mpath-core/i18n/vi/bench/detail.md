Thời gian đánh giá: 2026-12-01; Apple M2 Max (12 nhân, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### Độ trễ mặt dữ liệu

Đơn vị trong bảng: `ns`, càng nhỏ càng tốt; 1k gói vòng lặp tính trung bình trên mỗi gói.

| Tiêu chí                             | Giá trị trung bình |
| ------------------------ | ----------: |
| Mã hóa/giải mã tiêu đề khung dữ liệu |               60.8 |
| Mã hóa/giải mã khung ACK             |              104.0 |
| Gửi/nhận vòng lặp 1k gói (mỗi gói)   |            1,067.6 |
| Tái tổ hợp mất thứ tự 4 luồng 1 MiB  |          139,725.3 |
| Khôi phục SACK 4 đường, 5% mất gói   |        1,610,945.6 |

### Thông lượng mặt dữ liệu

Đơn vị trong bảng: `GiB/s`, càng lớn càng tốt.

| Tiêu chí                             | Thông lượng |
| ------------------------ | ----: |
| Mã hóa/giải mã tiêu đề khung dữ liệu |       19.93 |
| Tái tổ hợp mất thứ tự 4 luồng 1 MiB  |        6.99 |
| Khôi phục SACK 4 đường, 5% mất gói   |        0.75 |

1k gói vòng lặp đạt 0,94 Mpps.

### Phương pháp đánh giá

Mỗi tiêu chí được làm nóng độc lập 3 giây, sau đó thu thập 100 mẫu và lấy giá trị trung bình. Mã hóa/giải mã tiêu đề khung và ACK sử dụng tải 1300 byte; khôi phục 4 đường cố định 5% mất gói và tổng cộng 1,3 MB; tái tổ hợp mất thứ tự sử dụng tin nhắn 1 MiB, mỗi khối đến không theo thứ tự.

### Tái tạo

```sh
cargo bench -p mpath-core --bench core_hotpath
```
