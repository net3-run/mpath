單機 Criterion 微基準測試（Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`）。相同緩衝區上的 seal+open 往返：

![mpath-obfs 各演算法隨封包長度的吞吐量](https://x-0.kdns.fr/toIMjfC8eQyrdEw9IETTUrpUdtRg9T7GvhvwsTf7MTU)

表格內單位為 `MiB/s`，數值越大越好：

| 演算法              |   64 B |  512 B |  1400 B |
| ----------------- | -----: | -----: | ------: |
| ihash obfs        | 3487.5 | 9627.7 | 11735.4 |
| AES-128-GCM       | 1028.7 | 2124.0 |  2117.4 |
| obfs + AEAD-128   |  934.1 | 1997.9 |  2041.6 |
| obfs + AEGIS-128L |  525.3 | 2853.8 |  4488.5 |
