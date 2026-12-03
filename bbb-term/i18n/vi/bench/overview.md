Vi chuẩn Criterion trên một máy (Apple M2 Max (12 nhân, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Thông lượng phân tích VT trên màn hình 200×60:

![bbb-term – Thông lượng phân tích terminal cho các tải khác nhau](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

Đơn vị trong bảng: `MiB/s`, giá trị càng lớn càng tốt:

| Tải                | Thông lượng |
| --------------- | -----: |
| SGR lặp            |      1039,1 |
| ASCII thuần        |       700,3 |
| ANSI/UTF-8 hỗn hợp |       673,0 |
| Cuộn màn hình      |       507,5 |
| CJK thuần          |       315,8 |
| CJK hỗn hợp        |       206,3 |

Mã hóa delta 19,7 µs, giải mã delta 30,4 µs, render ANSI 27,5 µs, dự đoán phím 44,2 ns.
