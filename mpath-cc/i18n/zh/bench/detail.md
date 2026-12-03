评测时间：2026-12-01；Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`。

### 模式耗时

表内单位 `ns/op`，越小越好。

| 模式      | 均值 |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |

### 评测方法

每个模式先用 200 个包、40 ms RTT、1200 字节负载预热到稳态，再测量一次 ACK、一次 `decision` 与一次 `on_sent_at`。三种模式共用同一组输入，避免路径状态与样本顺序带来的偏差。

### 复现

```sh
cargo bench -p mpath-cc --bench cc_hotpath
```
