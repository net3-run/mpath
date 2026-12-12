[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# 多路径拥塞控制

为每条逻辑路径提供无 I/O、无分配、无 trait 对象的拥塞控制：输入确认、丢包与超时样本，输出窗口、pacing 与发送决定。时间由调用方传入 `Instant`，控制器不启动定时器。

同一连接的多条路径各持独立实例。四种算法用 `match` 静态分派，运行中可原地切换并继承窗口、RTT、在途字节与 pacing 状态。

- [性能对比](#性能对比)
- [使用与接口](#使用与接口)
  - [构造与切换](#构造与切换)
  - [事件输入](#事件输入)
  - [发送登记与查询](#发送登记与查询)
  - [模式](#模式)
  - [配置](#配置)
  - [编解码与数值工具](#编解码与数值工具)
- [性能评测明细](#性能评测明细)
  - [模式耗时](#模式耗时)
  - [评测方法](#评测方法)
  - [复现](#复现)

## 性能对比

单机 Criterion 微基准（Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`）。每个样本完成一次 ACK 入队、一次发送决定与一次发送时间戳：

![mpath-cc 各拥塞模式单次决策耗时](https://x-0.kdns.fr/sHyMUW05cTAVDiFjyR1H-v_UMCmRxuOOM7Wb8cdouzk)

表内单位 `ns/op`，越小越好：

| 模式      | 均值 |
| --------- | ---: |
| Highspeed | 83.1 |
| Smooth    | 54.5 |
| Balanced  | 45.2 |


## 使用与接口

```rust
//! 演示提交确认与丢包样本、消费发送决定并原地切换拥塞控制模式。

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // 传输层上报一次路径确认样本
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // 调度器查询当前是否可发送及单批突发上限
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // 运行中原地切换模式，保留窗口、RTT、在途字节与 pacing 状态
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // 发生丢包事件使 Balanced 窗口退让
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // 再次切换时继承缩减后的窗口，而非重新慢启动
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### 构造与切换

`Congestion::new(mode, cfg, now)` 创建指定模式的控制器，`with_default(cfg, now)` 使用 `Highspeed`，`new_with_tuning` 额外指定高速引擎参数，`from_core` 从既有 `CoreState` 恢复。

`switch_mode(mode, now)` 原地替换算法并返回 `SwitchEvent`，其中包含旧模式、新模式与继承的 `cwnd`、`ssthresh`、`srtt`、`min_rtt`、`inflight`、`pacing_rate`。

`mode`、`cfg`、`tuning` / `set_tuning`、`core_ref` / `into_core` 用于查询或迁移内部状态。

### 事件输入

`AckSample` 的字段包括 `now`、`pkt_num`、`acked_byte`、`rtt`、`ack_delay`、`delivered` 与 `delivered_time`；`ack_delay` 会从排队延迟中扣除。`on_ack` 提交单次确认，`on_ack_with` / `on_ack_rate` 可附带额外速率样本。

`LossSample` 的 `persistent` 表示一个恢复轮次仍未修复。`on_loss` 提交丢包，`on_loss_detail(sample, repeat_loss)` 用 `repeat_loss` 标记重传包再次丢失（LADR）；恢复冷却期内的重复丢包不会重复减窗。

`on_timeout(now)` 清空在途字节、窗口降到下限并重新探测。`on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` 处理 ECN 拥塞标记，`refund_spurious_loss(byte)` 归还误判丢包。

### 发送登记与查询

`on_sent(byte)` 登记交给网卡的字节数；`on_sent_at(byte, now)` 同时记录发送时刻，供 pacing 计算；`on_overhead_at` 登记含头开销的发送量。

`decision(now)` 返回 `SendDecision`：

- `can_send`：在途字节是否小于窗口。
- `pacing_delay`：距下一次 pacing 时间窗开启还需等待多久。
- `cwnd`、`inflight`：当前窗口与在途字节。
- `burst_byte_max`：单次突发上限，取 `min(配置上限, cwnd)`；`Smooth` 再收紧到 8 KiB。调用方仍需与路径 MTU 和发送队列余量取最小值。

`pto()` 返回重传超时估计，无样本时为一秒；`pacing_wait_for(byte, now)` 返回发送指定字节数需等待的时间。

`snapshot()` 返回 `CongestionSnapshot`，含 `mode`、`cwnd`、`ssthresh`、`srtt`、`min_rtt`、`inflight`、`pacing_rate`、`queue_delay`、`loss_ppm` 与 `state`。`cwnd`、`ssthresh`、`srtt`、`min_rtt`、`inflight`、`pacing_rate`、`state`、`loss_ppm` 提供快捷访问。

### 模式

| 模式        | 思路                                                          | 用途                 |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | 估计带宽与最小 RTT，按 ProbeBw 轮转并做 ProbeRtt 降窗探测     | 大文件、备份         |
| `Smooth`    | 以排队延迟逼近目标值，周期性刷新基线 RTT                      | 后台更新、视频、游戏 |
| `Balanced`  | 慢启动、三次方增长、RFC 9438 丢包退让（beta = 0.7）与恢复冷却 | 默认通用             |
| `Fixed`     | 固定窗口与固定 pacing 速率                                    | 受限链路、确定性测试 |

`Highspeed` 结合交付带宽、排队延迟梯度与丢包斜率调整 pacing。排队延迟低于 10 ms 且不上升时按随机丢包处理：窗口不动，pacing 补偿到 `带宽 / (1 - 丢包率)`，上限 +25%，真丢失由选择性重传补齐。识别到 ISP 令牌桶裁切后锁定实测速率，限速解除时按 `2x → 4x → 8x` 阶梯探测。

`Smooth` 的排队延迟为 `rtt - min_rtt - ack_delay`，未超标且丢包未恶化时跳过减半；基线 RTT 在 60 秒窗口后刷新。单次突发上限固定为 8 KiB。

`Fixed` 忽略确认与丢包对窗口的影响，只更新统计；新建实例使用配置中的固定速率，运行中切入时沿用当前 pacing 速率。

### 配置

| 字段                 | 默认值      | 含义                          |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 字节 | 初始窗口                      |
| `min_cwnd`           | 2 400 字节  | 窗口下限                      |
| `max_cwnd`           | 64 MiB      | 窗口上限                      |
| `pacing_gain_ppm`    | 1 000 000   | pacing 增益，百万分之一为单位 |
| `burst_byte_max`     | 64 KiB      | 单次突发上限                  |
| `target_queue_delay` | 10 ms       | `Smooth` 的目标排队延迟       |

`Fixed` 模式下 `pacing_gain_ppm` 表示固定 pacing 速率，单位为字节每秒，而不是增益。`sanitized()` 会把窗口与目标延迟夹到合理范围。

### 编解码与数值工具

`CongestionConfig`、`CongestionMode`、`CongestionState` 与 `CongestionSnapshot` 实现 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 的 `Encode` 与 `Decode`。`Duration` 编码为微秒 `u64`，模式与状态编码为 `u8`；未定义的枚举值返回错误。`SendDecision` 与 `HighspeedTuning` 只在本地使用，不进入线格式。

`num` 模块提供 `mul_div`、`mul_div_ppm`、`mul_div_ns`、`byte_per_sec`，用 64 位定点运算避免软件 128 位除法；`time` 模块提供 `micro`；`MinMax` 是 O(1) 滑动窗口极值过滤器。需要自行估算交付带宽时，可直接使用 `DeliveryRateEstimator` 与 `RateSample`、`PktRateState`。

## 性能评测明细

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


