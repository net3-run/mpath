單機 Criterion 微基準測試（Apple M2 Max（12 核心，64 GiB），macOS arm64，`rustc 1.102.0-nightly`）。資料面吞吐量：

![mpath-core 資料面熱路徑吞吐量](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

表內單位 `GiB/s`，越大越好：

| 負載                         | 吞吐量 |
| ------------------------ | ----: |
| 資料幀標頭編解碼             |  19.93 |
| 1 MiB 四路亂序重組           |   6.99 |
| 4 路徑 5% 封包遺失 SACK 復原 |   0.75 |

單次操作：幀標頭編解碼 60.8 ns，ACK 編解碼 104.0 ns；1k 封包迴環 1.07 ms（1.07 µs/封包）。
