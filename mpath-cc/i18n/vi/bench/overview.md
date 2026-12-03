Microbenchmark Criterion đơn máy (Apple M2 Max (12 nhân, 64 GiB), macOS arm64, `rustc 1.102.0-nightly`). Mỗi mẫu hoàn thành một lần đưa ACK vào hàng đợi, một lần quyết định gửi và một lần đóng dấu thời gian gửi:

![Thời gian quyết định đơn lần cho từng chế độ tắc nghẽn của mpath-cc](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

Đơn vị trong bảng `ns/op`, càng nhỏ càng tốt:

| Chế độ    | Trung bình |
| --------- | ---: |
| Highspeed |       83.1 |
| Smooth    |       54.5 |
| Balanced  |       45.2 |
