單機 Criterion 微基準（Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`）。每個樣本完成一次 ACK 入隊、一次發送決定與一次發送時間戳：

![mpath-cc 各擁塞模式單次決策耗時](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

表內單位 `ns/op`，越小越好：

| 模式      | 均值 |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |
