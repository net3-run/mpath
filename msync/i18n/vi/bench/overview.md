Trên 7 nhóm đường truyền công cộng thực tế (tổng hợp UDP 4 cổng, so sánh với `rsync`; các đường truyền hết thời gian chờ được tính theo giới hạn dưới của thời gian chờ vào trung bình nhân cùng điều kiện `≥`):

![So sánh hiệu suất truyền tải công cộng đa máy chủ của msync](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/raw/msync/bench/chart.svg)

| Kịch bản kiểm tra                 | msync (s) |   rsync -a (s) | rsync -az (s) | Tăng tốc so với -a | Tăng tốc so với -az |
| :----------------------- | --------: | -------------: | ------------: | -----------: | ------------: |
| Tệp đơn không nén được `.tar.xz` |      3.24 | ≥10.83 (1 hết thời gian chờ) |             - |       ≥3.34x |             - |
| Tệp đơn nén được `.tar`      |      2.62 |  ≥8.67 (1 hết thời gian chờ) | ≥6.09 (1 hết thời gian chờ) |       ≥3.31x |        ≥2.33x |
| 2290 tệp nhỏ đã giải nén        |      2.51 | ≥10.68 (2 hết thời gian chờ) | ≥6.49 (1 hết thời gian chờ) |       ≥4.26x |        ≥2.59x |
| Tăng dần ở phần cuối +64 KiB         |      1.74 |           4.52 |          4.16 |        2.60x |         2.39x |
| Tăng dần ở phần giữa +64 KiB         |      1.42 |           4.08 |          3.74 |        2.88x |         2.64x |
