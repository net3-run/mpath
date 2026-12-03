# 007 Aspera/Raysync 风格自适应拥塞控制（无喷泉码）与 ECF/BLEST 多路径调度

状态：Done
前置依赖：`004`, `005`

## 论文与协议设计目标

对标 **IBM Aspera FASP** 与 **镭速（Raysync）**，在 **严禁使用喷泉码** 的前提下，融合 **BBRv3 / Copa / PCC Vivace** 与 **MPQUIC ECF/BLEST** 文献机制：

1. **Pacing 驱动 + 延迟梯度主动避拥塞（Aspera LAQ / Copa / Vivace）**：
   - 持续跟踪各路径平滑 `min_rtt`（带周期老化重学以应对路由切换）与单向/往返排队延迟梯度 $\Delta d / \Delta t$。
   - 区分**队列增长导致的拥塞丢包**与**无线/跨洋随机丢包**（若排队延迟接近 `0` 即使出现随机丢包也绝不盲目对半砍速率，仅通过高精度选择性 SACK/NACK 精准补传丢失序号）。
2. **ISP Policer 智能识别与动态重探测（突破 2023–2025 trTCM 限速瓶颈）**：
   - 优化 `Highspeed` 的 `maybe_lock_policer` / `verify_lt_lock`，区分 500–2000ms 真实 Bufferbloat 抖动与 ISP 令牌桶突发后硬裁切（trTCM）。
   - 当限速释放或带宽提升（例如 10 Mbps -> 100 Mbps）时通过定期可控 probe 解锁并爬坡，防止长期锁死低速挡。
3. **选择性 NACK 与毫秒级快速恢复**：
   - 强化高丢包乱序链路（GE 突发丢包 + 抖动）下的 RACK 时间/包数双阈值识别与 64-bit SNACK 紧凑上报，避免虚警重传浪费上行带宽；`Smooth` 模式严格对延迟梯度温和退让以保护前景交互流量。
4. **异构多路径调度（ECF / BLEST / 流级隔离）**：
   - 在多 UDP 路径及 UDP+TCP 混合路径上实现 **ECF (Earliest Completion First) / BLEST (Blocking Estimation)** 调度判断：当有序流发送窗口被慢路径 RTT 阻塞时优先等待或重注入到快路径，避免接收端重排缓冲区撑爆或 Head-of-Line 停顿。

## 验收标准

- 在 `mpath-sim` 涵盖 High-Loss（10%–30% 随机与 GE 突发丢包）、70 Mbps 无队列 policer、500–1500ms Bufferbloat、RTT 偏斜多路径与前后台流共存场景中达成接近理论极限带宽利用率（>92%）且无过度重传放大。

## 完成情况

- `mpath-cc`（`Highspeed`）：完成延迟梯度与随机丢包解耦（排队延迟较低且未上升时不砍窗，pacing 做受控丢包率补偿）、trTCM policer 超时解锁及 `2x -> 4x -> 8x` 阶梯重探、`inflight_lo` 无丢包恢复。
- `mpath-core`：实现 `path/pmtud.rs` 二分上探、黑洞降档到 `MTU_MIN (1200)` 与大包重分片；新增 `MpSession::add_path_with_meta` 支持 1280-MTU 覆盖网（Tailscale/WireGuard）安全初始预算；加固 RACK 双阈值与 ECF/BLEST RTT 偏斜多路径调度；新增 `pmtud.rs`、`sched.rs`、`mpath-cc` 与 `mpath-sim` 回归测试验证通过。
