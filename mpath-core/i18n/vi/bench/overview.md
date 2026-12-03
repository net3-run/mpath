Microbenchmark Criterion trên một máy (Apple M2 Max (12 nhân, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Thông lượng mặt phẳng dữ liệu:

![Thông lượng đường dẫn nóng của mặt phẳng dữ liệu mpath-core](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

Đơn vị trong bảng là `GiB/s`, càng lớn càng tốt:

| Tải                                                              | Thông lượng |
| ------------------------ | ----: |
| Mã hóa/giải mã tiêu đề khung dữ liệu                             |       19.93 |
| Tái tổ hợp 1 MiB dữ liệu không theo thứ tự trên bốn đường truyền |        6.99 |
| Khôi phục SACK trên 4 đường truyền với 5% mất gói                |        0.75 |

Mỗi thao tác: mã hóa/giải mã tiêu đề khung 60.8 ns, mã hóa/giải mã ACK 104.0 ns; thời gian loopback 1k gói là 1.07 ms (1.07 µs/gói).
