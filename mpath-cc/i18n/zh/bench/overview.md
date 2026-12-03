单机 Criterion 微基准（Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`）。每个样本完成一次 ACK 入队、一次发送决定与一次发送时间戳：

![mpath-cc 各拥塞模式单次决策耗时](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

表内单位 `ns/op`，越小越好：

| 模式      | 均值 |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |
