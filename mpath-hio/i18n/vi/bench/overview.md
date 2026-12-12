Đo thực tế loopback cục bộ (3 cách triển khai × 2 loại kịch bản): mpath so với QUIC đạt tổng hợp khoảng 1,5 lần (throughput luồng 1,68 lần, P50 RTT 1,38 lần), so với TCP thì throughput luồng là 0,07 lần, P50 RTT là 1,45 lần.

![So sánh throughput luồng và RTT đầu cuối của mpath-hio với đối thủ](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## So sánh với đối thủ

### Throughput luồng

Đơn vị trong bảng là `MiB/s`, giá trị càng lớn càng tốt:

| Triển khai | Throughput luồng | So với mpath | So với QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### Độ trễ khứ hồi

Đơn vị trong bảng là `µs`, giá trị càng nhỏ càng tốt。Định dạng so với QUIC/TCP là `tỷ lệ P50 / tỷ lệ P95`:

| Triển khai | P50 | P95 | So với QUIC (P50/P95) | So với TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## Đường nóng nội bộ

Vi benchmark Criterion trên một máy (Apple M2 Max (12 nhân, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`)。Đường nóng zero-copy và page pool:

![Thời gian đường nóng zero-copy và memory pool của mpath-hio](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

Đơn vị trong bảng là `ns/op`, càng nhỏ càng tốt:

| Đường đi | Trung bình |
| ----------------------- | -----: |
| GRO zero-copy dùng chung 44 đoạn | 187,2 |
| GRO sao chép 44 đoạn | 1590,4 |
| Page pool seal/open 1380 B | 183,6 |
| Heap copy seal/open 1380 B | 179,3 |

UDP 64×1380 gửi-nhận theo lô 352,0 µs (239,3 MiB/s), RTT loopback TCP 37,2 µs; mỗi phiên timer wheel từ 11,5 đến 40,6 ns。

Xem chi tiết từng mục ở phần "Chi tiết đánh giá hiệu năng" cuối bài。
