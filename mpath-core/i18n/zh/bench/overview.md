单机 Criterion 微基准（Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`）。数据面吞吐：

![mpath-core 数据面热路径吞吐](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

表内单位 `GiB/s`，越大越好：

| 负载                     |  吞吐 |
| ------------------------ | ----: |
| 数据帧头编解码           | 19.93 |
| 1 MiB 四路乱序重组       |  6.99 |
| 4 路径 5% 丢包 SACK 恢复 |  0.75 |

单次操作：帧头编解码 60.8 ns，ACK 编解码 104.0 ns；1k 包回环 1.07 ms（1.07 µs/包）。
