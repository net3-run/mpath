Kết quả so sánh trung bình hình học dựa trên 9 máy vật lý dị cấu (cùng máy, cùng tần số, kiểm tra `parity` xác định đạt):

![So sánh tăng tốc che mờ bbb và hiệu năng máy thực tế đa chủ](https://x-0.kdns.fr/gS_lxeA4VqI5Ux4KB9oZQOgKp_P6Y_Ar1jmzUvPc5pk)

Đơn vị thông lượng là `MiB/s`, đơn vị độ trễ mã hóa/giải mã khứ hồi là `ns/op`:

| Byte tải | mpath-obfs (MiB/s) | AES-128-GCM (MiB/s) | mpath-obfs (ns) | AES-128-GCM (ns) | Tỉ lệ tăng tốc |
| -------- | -----------------: | ------------------: | --------------: | ---------------: | -----: |
| 64       |             1454.0 |               146.8 |            42.0 |            415.7 |          9.90x |
| 512      |             4663.7 |               199.9 |           104.7 |           2442.4 |         23.33x |
| 1400     |             5030.4 |               203.2 |           265.4 |           6569.1 |         24.75x |

Tổng hợp máy trạng thái terminal và đaplex port dùng chung (trung bình hình học):

| Chỉ số                                         |       Trung bình đo thực |
| ------------------------------- | -----------------------: |
| `bbb-term` Phân tích VT (200x60)               |              144.4 MiB/s |
| `bbb-term` Khác biệt màn hình / render ANSI    |        86.9 us / 63.1 us |
| `bbb-term` Phản hồi dự đoán phím               |               11.6 ns/op |
| `HioMpMux` Chuyển tiếp port dùng chung 4 phiên | 31.4 Kpps (31.81 us/pkt) |
| RTT phím vòng lặp (P50 / P95)                  |           31.2 / 67.2 us |
| Độ trễ chuyển đổi roaming đổi port UDP         |                 260.9 us |
