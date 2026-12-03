評測時間：2026-12-01；Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`。

### 模式耗時

表內單位 `ns/op`，越小越好。

| 模式      | 均值 |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |

### 評測方法

每個模式先用 200 個包、40 ms RTT、1200 位元組負載預熱到穩態，再測量一次 ACK、一次 `decision` 與一次 `on_sent_at`。三種模式共用同一組輸入，避免路徑狀態與樣本順序帶來的偏差。

### 重現

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
