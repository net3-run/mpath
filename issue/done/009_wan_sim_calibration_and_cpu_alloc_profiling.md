# 009 广域网高保真仿真对齐与 CPU/零堆分配 Profiling 体系

状态：Done（仿真引擎与回归体系已完成；多机对照校准随 `010` 持续）
前置依赖：`004`, `005`, `006`, `007`

## 仿真短板补齐（`mpath-sim`）

1. **补齐已实现但零覆盖的网络损伤模型**：为 GE 突发丢包（`ge_enter_ppm` / `ge_stay_ppm`）与显式乱序（`reorder_ppm` / `reorder_delay`）建立回归测试。
2. **对齐真实 WAN 特征**：
   - 双速三色 ISP policer（trTCM：初始突发全速 -> 突降硬限）及中途限速动态阶跃（100M -> 10M -> 100M）；
   - AQM（CoDel/FQ-CoDel）与 ECN CE 标记链路；
   - 500–2000 ms 深度 Bufferbloat 与非对称上下行链路（如前向 0% / 反向 ACK 20% 丢包、下行 100M / 上行 5M）；
   - 竞争背景流（TCP CUBIC Cross-Traffic 共瓶颈公平性验证）；
   - 真实有损/限速/jitter 的模拟 TCP（取消 `is_tcp == true` 跳过所有损伤的理想通道设定）；
   - 路径 PMTUD 黑洞（≤1280B MTU 限制与回退验证）及多路径大 RTT 偏斜/中途路由阶跃。
3. **接入真实 `mpath-qio` 运行时 + 仿真引擎加速**：
   - 对接 `qio::MockRuntime` 验证 `QioMpConn`/`driver.rs`/GSO/批处理/`MpShardHandle` 端到端行为；
   - `SimClock::wake_li` 改用 `BinaryHeap`（消除 $O(N)$ 扫表），去除 `SimWorld::send_packet` 每包 `rng.clone()` 与 `payload.to_vec()`。

## CPU 与内存 Profiling Harness

1. 将 `mpath-core/benches/core_hotpath.rs` 扩展为涵盖 **4–8 路径 + 5%/15% 丢包 SACK/SNACK**、**1 MiB 大块重组** 与复用流无泄漏的基准，新增 `mpath-qio` 环回 GSO/GRO/batch bench 与 `msync` 分块/增量热路径 bench。
2. 在 `mpath-core` 与 `mpath-qio` 关键测试加入零原子 `thread_local!` 全局分配器断言，验证稳态传输 0 次堆分配。
3. 固化 `perf stat` / `flamegraph` / `cargo bench` 采样脚本定位热点指令，量化每次优化的 CPU cycles/byte 与吞吐收益。

## 完成情况

- `mpath-sim/src/clock.rs`：替换为 `BinaryHeap<Reverse<u64>>` + `ihash::HashMap` 定时器堆，消除 $O(N)$ 扫表。
- `mpath-sim/src/world.rs` & `profile.rs`：切换零拷贝 `Bytes` 在途包传递并消除每包 `rng.clone()`，补齐 trTCM 峰值桶/阶跃、CoDel/ECN、PMTUD 1280B 黑洞与有损/抖动 TCP 载体 RTO 建模。
- 新增 `mpath-sim/tests/sim_wan.rs`、`sim_case.rs` 与 `sim_fault.rs`（含 Public WAN + 1280B 覆盖网异构四路径聚合验证）。
