Thời gian đánh giá: 2026-12-01; Apple M2 Max (12 nhân, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`.

### 64 byte

Đơn vị độ trễ trong bảng là `ns`, đơn vị thông lượng là `MiB/s`.

| Thuật toán              |  Độ trễ |   Thông lượng |
| ----------------- | ----: | -----: |
| ihash obfs        |  17.5 | 3487.5 |
| AES-128-GCM       |  59.3 | 1028.7 |
| obfs + AEAD-128   |  65.3 |  934.1 |
| obfs + AEGIS-128L | 116.2 |  525.3 |

### 512 byte

Đơn vị độ trễ trong bảng là `ns`, đơn vị thông lượng là `MiB/s`.

| Thuật toán              |  Độ trễ |   Thông lượng |
| ----------------- | ----: | -----: |
| ihash obfs        |  50.7 | 9627.7 |
| AES-128-GCM       | 229.9 | 2124.0 |
| obfs + AEAD-128   | 244.4 | 1997.9 |
| obfs + AEGIS-128L | 171.1 | 2853.8 |

### 1400 byte

Đơn vị độ trễ trong bảng là `ns`, đơn vị thông lượng là `MiB/s`.

| Thuật toán              |  Độ trễ |    Thông lượng |
| ----------------- | ----: | ------: |
| ihash obfs        | 113.8 | 11735.4 |
| AES-128-GCM       | 630.6 |  2117.4 |
| obfs + AEAD-128   | 654.0 |  2041.6 |
| obfs + AEGIS-128L | 297.5 |  4488.5 |

### Phương pháp đánh giá

Mỗi vòng lặp thực hiện seal rồi open ngay trên cùng một vùng đệm, sau đó kiểm tra độ dài của văn bản rõ. `ihash obfs` chỉ thực hiện làm nhiễu và kiểm tra tính toàn vẹn; `AES-128-GCM` sử dụng triển khai độc lập của `aes-gcm`; `obfs + AEAD-128` và `obfs + AEGIS-128L` kết hợp phần đầu làm nhiễu với AEAD tương ứng. Bảng chống phát lại của AEGIS được tái sử dụng giữa các mẫu, bộ đếm tăng dần sau mỗi vòng.

### Tái hiện

```sh
cargo bench -p mpath-obfs --bench obfs_hotpath
```
