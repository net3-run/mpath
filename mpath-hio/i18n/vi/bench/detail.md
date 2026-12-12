### So sánh end-to-end cục bộ

Môi trường đánh giá: Apple M2 Max (12 nhân, 64 GiB), macOS aarch64; parity `0x325c8c49406cb3d4`.

#### Thông lượng luồng

Đơn vị trong bảng là `MiB/s`, giá trị càng lớn càng tốt. Hệ số tương đối là kết quả của việc lấy triển khai hiện tại chia cho triển khai cơ sở tương ứng:

| Triển khai  | stream | So với mpath | So với tcp | So với quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### Độ trễ khứ hồi

Đơn vị trong bảng là `µs`, giá trị càng nhỏ càng tốt:

| Triển khai  | P50 | P95 | So với mpath P50 | So với mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

Lệnh tái hiện:

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

Dữ liệu gốc: [mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json).

### Đường đi nóng nội bộ

Thời gian đánh giá: 2026-12-01; Apple M2 Max (12 nhân, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

#### Sao chép-zero và trang đệm

Đơn vị độ trễ trong bảng là `ns`, đơn vị thông lượng là `GiB/s`.

| Đường đi                    |   Độ trễ |  Thông lượng |
| ----------------------- | -----: | ----: |
| GRO chia sẻ sao chép-zero 44 đoạn    |  187.2 | 302.0 |
| GRO sao chép 44 đoạn          | 1590.4 |  35.6 |
| Trang đệm seal/open 1380 B   |  183.6 |   7.0 |
| Sao chép heap seal/open 1380 B |  179.3 |   7.2 |

Thông lượng GRO được tính theo số byte của các slice hoặc bản sao, không bao gồm xử lý giao thức sau đó; cả đường đi trang đệm và heap đều bao gồm một lần seal/open hoàn chỉnh.

#### Vòng lặp định thời

Đơn vị tổng thời gian trong bảng là `ns`, thời gian mỗi phiên được chia đều theo số phiên.

| Số phiên |    Tổng thời gian | Mỗi phiên |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP và TCP

Đơn vị độ trễ trong bảng là `µs`, đơn vị thông lượng là `MiB/s`.

| Cơ sở                 |  Độ trễ |  Thông lượng |
| -------------------- | ----: | ----: |
| UDP 64×1380 gửi nhận theo lô | 352.0 | 239.3 |
| TCP khứ hồi loopback 1380 B  |  37.2 |  70.8 |

#### Phương pháp đánh giá

Đường đi chia sẻ GRO chỉ slice gói siêu 44 đoạn, đường đi sao chép cũng sao chép cùng số byte; cả đường đi trang đệm và heap đều hoàn thành một lần seal/open 1380 byte. Cơ sở UDP gửi 64 datagram 1380 byte mỗi vòng và thu hồi toàn bộ; cơ sở TCP hoàn thành một lượt khứ hồi trên kết nối loopback; vòng lặp định thời thực hiện một lần upsert và quét hết hạn ở các mức 1, 64, 1024 và 10000 phiên.

#### Tái hiện

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```
