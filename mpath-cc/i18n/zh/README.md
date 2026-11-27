# 多路径拥塞控制

`mpath-cc` 为每条逻辑路径提供拥塞控制接口与共享状态（`CcAlgorithm` / `CoreState`），具体策略通过 [mpath-cc-mix](https://atomgit.com/net3/mpath/tree/main/mpath-cc-mix) 等可插拔策略 crate 组装；传输层将确认、丢包与超时事件喂给它，调度器只消费发送决定。

控制器不读写 socket，不启动定时器，不做内存分配；时间由调用方传入 `Instant`。同一连接的多条路径各自持有独立实例，一条路径的拥塞不影响另一条路径的窗口。

四种算法用 `match` 静态分派。运行中可原地切换模式，窗口、RTT 与 pacing 状态随之继承，不重连，不丢在途数据。

确认路径只用 64 位定点运算：乘积溢出时走移位相减的宽除法，不触发 `__udivti3` / `__divti3` 软件 128 位除法，CUBIC 立方根也使用硬件 64 位除法。

## 使用

```rust
//! Feed one ACK sample, consume a send decision, then switch mode in place.

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, CongestionConfig, CongestionMode, LossSample};
use mpath_cc_mix::Congestion;

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // The transport reports one acknowledgement for this path.
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // The scheduler asks whether it may send and how much to batch.
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // Switching replaces the controller in place and keeps window, RTT,
  // flight and pacing state.
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // A loss event halves the balanced window.
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // The last switch reuses the reduced window instead of resetting it.
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

## 接口

### `new(mode, cfg, now)`

创建指定模式的控制器。`with_default` 使用默认的高速模式。

### `on_ack(sample)`

提交一次确认。控制器更新平滑 RTT、最小 RTT、在途字节与带宽估计，并调整窗口和 pacing 速率。

### `on_loss(sample)` / `on_loss_detail(sample, repeat_loss)`

提交一次丢包。`persistent` 表示一个恢复轮次仍未修复，`repeat_loss` 区分重传包再次丢失（LADR）。恢复冷却期内的重复丢包不会重复减窗。

### `on_timeout(now)`

超时：清空在途字节，窗口降到下限，重新进入探测。

### `CcAlgorithm`

四套控制器均实现统一 `CcAlgorithm` 接口并在 `Congestion` 上静态分派，上层可按路径无堆分配接入或替换拥塞算法。

### `pto()`

返回重传超时估计，由平滑 RTT 与 RTT 方差计算；尚未收到样本时为一秒。

### `on_sent(byte)` / `on_sent_at(byte, now)`

登记已交给网卡的字节数。带 `now` 的版本同时记录发送时刻，用于计算 `pacing_delay`。

### `decision(now)`

返回本次发送决定：

- `can_send`：在途字节是否小于窗口。
- `pacing_delay`：距下一次 pacing 时间窗开启还需等待多久。
- `cwnd`、`inflight`：当前窗口与在途字节。
- `burst_byte_max`：单次突发上限，取 `min(配置上限, cwnd)`；`Smooth` 会再收紧到 8 KiB。调用方仍需与路径 MTU 和发送队列余量取最小值。

### `switch_mode(mode, now)`

原地替换控制器，返回 `SwitchEvent`，包含旧模式、新模式与被继承的窗口、阈值、RTT、在途字节与 pacing 速率。切换不重置流量状态。

### `snapshot()`

返回路径拥塞可观测快照 `CongestionSnapshot`。`queue_delay` 已扣除 `ack_delay`，四种模式定义一致。

## 模式

| 模式        | 思路                                                        | 用途                 |
| ----------- | ----------------------------------------------------------- | -------------------- |
| `Highspeed` | 估计带宽与最小 RTT，按 ProbeBw 增益轮转与 ProbeRtt 降窗探测 | 大文件、备份         |
| `Smooth`    | 以排队延迟逼近目标值，周期性刷新基线 RTT                    | 后台更新、视频、游戏 |
| `Balanced`  | 慢启动、三次方增长、丢包减半与恢复冷却                      | 默认通用             |
| `Fixed`     | 固定窗口与固定 pacing 速率                                  | 受限链路、确定性测试 |

`Highspeed` 基于交付带宽与最小 RTT 估计，结合排队延迟梯度、连续丢包率斜率与重复丢包微调 pacing（LADR / Vivace / STORM），避免广域网随机丢包触发连续降窗。

排队延迟低于 10 ms 且不上升时，丢包判为随机丢包：窗口不动，pacing 按 `带宽 / (1 - 丢包率)` 补偿，上限 +25%，由选择性重传补齐真丢失的序号。仅当排队延迟或丢包斜率同时抬升时才收缩 `inflight_lo`；随后的无丢包轮次再按每轮 1/8 回涨，避免一次拥塞把速率永久锁死。

识别到 ISP 令牌桶硬裁切后，控制器锁定实测交付速率并逐轮校验。锁定持续 3 秒且 16 轮后自动解锁，并按 `2x → 4x → 8x`（不超过锁定前速率）阶梯探测：限速仍在则被裁切后重新锁定，限速解除则依次爬升，避免长期停留在 10 Mbps 这类旧档位。

`Smooth` 的排队延迟为 `rtt - min_rtt - ack_delay`，排队延迟未超标且丢包率未恶化时跳过随机丢包减半；基线 RTT 在 60 秒窗口到期后刷新，允许路径真实基线抬升时旧值被替换。它的单次突发上限固定收紧到 8 KiB，避免一次灌入过多数据形成排队。

`Fixed` 忽略确认与丢包对窗口的影响，只更新统计，便于复现实验。新建实例使用配置中的固定速率；运行中切入 `Fixed` 时沿用当前 pacing 速率，以满足切换继承。

## 配置

| 字段                 | 默认值      | 含义                          |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 字节 | 初始窗口                      |
| `min_cwnd`           | 2 400 字节  | 窗口下限                      |
| `max_cwnd`           | 64 MiB      | 窗口上限                      |
| `pacing_gain_ppm`    | 1 000 000   | pacing 增益，百万分之一为单位 |
| `burst_byte_max`     | 32 KiB      | 单次突发上限                  |
| `target_queue_delay` | 10 ms       | `Smooth` 的目标排队延迟       |

`Fixed` 模式下 `pacing_gain_ppm` 表示固定的 pacing 速率，单位为字节每秒，而不是增益。

按组覆盖与运行中下发配置由上层完成，控制器只接收最终的 `CongestionConfig`。

## 编解码

所有类型实现 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 的 `Encode` 与 `Decode`。`Duration` 在线路上编码为微秒 `u64`，模式与状态编码为 `u8`。解析到未定义的枚举值会返回错误，不会静默取默认值。
