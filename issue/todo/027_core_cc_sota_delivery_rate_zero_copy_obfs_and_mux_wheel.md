# Issue 027: 核心传输栈与拥塞控制 SOTA 重构（时间轮 / 零拷贝混淆 / BBRv3 交付率 / L1d 瘦身）

状态：Todo
优先级：P0
依赖：`026`

## 竞品与论文对标

- `../tquic`（`src/endpoint.rs` / `src/timer_queue.rs` / `src/congestion_control/{delivery_rate,minmax}.rs`）、`../picoquic`（`picosplay` `cnx_by_wake_time`）、`../noq`（`assembler.rs` / `varint.rs`）、`../gm-quic`、`../xquic`（`fec_schemes`）。
- 论文：RFC 9002（RTT/PTO）、`draft-cheng-iccrg-delivery-rate-estimation`、Kathleen Nichols 3-sample MinMax、RFC 9438（CUBIC）、GF(256) Split-Nibble SIMD FEC（`fearless_simd`）。

## 复杂度分析与优化清单

1. **`mpath-qio` 事件循环与多会话调度 ($O(M \cdot P) \to O(1)$ 均摊)**
   - **现状**：`QioMpMux::drive_all` 每次事件扫描全量 `entry_map`；`MuxInner` 缺失 Linux `UDP_GRO` cmsg 拆分（`QioUdpLink::from_sock` 已开启 `UDP_GRO` 但 `mux.rs` 未拆包导致合批包被 `ObfsKey::open_in_place` 静默丢弃），缺失 `recvmmsg` / `UDP_SEGMENT` GSO / ECN / `EMSGSIZE` 0-RTT PMTUD；`driver.rs`（`TICK_MAX = 50ms`）与 `mux.rs`（`MUX_TICK_MAX = 25ms`）空闲高频空转，与 `driver.rs` 重复约 300 行泵逻辑；`mux.rs:770,845` 调用 `shard_pair_full()` 分配并丢弃多余 ring；`rx_arena: BytesMut`（256 KiB）产生二次拷贝并在慢流乱序时钉死整块 Slab。
   - **目标**：
     - 在 `026` 基础上将 `QioMpMux` 改为活跃会话 Dirty Queue + Timer Min-Heap/分层时间轮，事件复杂度从 $O(M \cdot P)$ 降至 $O(1)$ 均摊 + $O(\log M)$；
     - 抽取 `driver.rs` 与 `mux.rs` 共享传输泵（统一获得 `UDP_GRO` 拆分、`recvmmsg`、GSO、`EMSGSIZE` 0-RTT 缩窄与 ECN）；精确按 `next_timer` 休眠，空闲零唤醒；
     - 评估 `SO_REUSEPORT` 按 8B `wire_sid` 路由至 thread-per-core 多核扩展；替换 `mux.rs` 无用 `shard_pair_full()` 为轻量化 `OneSlot`/独立 `wake`。

2. **`mpath-obfs` 就地真零拷贝与单遍密码学/混淆选型**
   - **现状**：`ObfsLink` TX 对每包 `memmove(+20B)` + `scratch: Vec` 拷贝 + GSO/`sendmmsg`/`try_send_to` 回退链最多重复加密 4 次；RX `open_shift` 每包 `memmove(-20B)` 且单包坏 tag 拖垮整批 GRO、全部坏包返回 `Some(Ok(0))` 提前退出 drain 循环；32-bit `ihash` tag 抗伪造仅 $2^{-32}$ 且为双遍内存扫描。
   - **目标**：为 `SlabPage` 增加前置 `head` 游标并在 `TxSink::acquire` 预留 `OBFS_HDR_LEN` headroom，实现收发零 `memmove` / 零 `scratch` 拷贝；分离加密批次状态避免重复加密；支持可选单遍 AEAD 模式与 64-bit 防重放滑动位图。

3. **`mpath-cc` BBRv3 交付率采样、Kathleen Nichols MinMax 与 EDT Pacing**
   - **现状**：`update_bw` 未按 `SentPacket` 快照 `(delivered, delivered_time, first_sent_time, app_limited)` 与 `max(send_elapsed, ack_elapsed)` 计算交付率（ACK 压缩下失真）；时间驱动 Round 在排队延迟上升时漂移；`CoreState::pto` (`3*srtt + 4*rttvar`) 比 RFC 9002 慢 2.5~3x；`mul_div` 在部分路径仍触发 `__udivti3`（`core_state` 可改 2 的幂定点缩放）；`on_sent_at` Token Bucket 在高频小包下丢亚字节余数；`Smooth` 8 KiB `BURST_BYTE_MAX` + 150 µs 唤醒锁死理论上限约 426 Mbps；`WindowedMax<10>` 等为线性扫描。
   - **目标**：引入 `DeliveryRateEstimator` + 交付驱动 Round；改用 3-sample $O(1)$ Nichols MinMax；改用无截断误差的 EDT（Earliest Departure Time）；按 RFC 9002 修正 PTO；使用整数/查找表实现无 `cbrt()` 的 CUBIC；`WindowedMax` 对接 `coarsetime` / 相对单调整数。

4. **`mpath-core` 结构体缓存瘦身、流式交付、线协议精简与系统化 FEC**
   - **现状**：`LinkPath` 内嵌数十个 16B `Instant`/`Option<Instant>` 致单路径膨胀至 ~4.5 KiB；`AckFrame` 584B 在 `tx_data`/`rx` 反复栈清零，且每包携带未使用的 `recv_rate_bps`(8B) + `ts_echo_us`(4B) + `Header::reserved`/`ts_us`；`Block` 乱序插入使用 `Vec::insert`（$O(S^2)$）且整块阻塞不可流式交付；`Stream` 无序队列 `VecDeque::remove` 为 $O(S)$；完全缺失单路径/低延迟 FEC。
   - **目标**：内部时间戳统一相对 `session.base` 的 `u64` ns / `u32` µs（`LinkPath` 压至 ~1.5 KiB 并加 `size_of` 编译期断言）；复用 session 级 `AckFrame`/`AckBatch` scratch 消除清零与堆分配；流式前缀交付（`VecDeque`）消除 $O(S^2)$；无序流拆分双队列达到 $O(1)$；线协议清理死字段并评估 QUIC 2-bit VarInt；按需实现可插拔 GF(256) Split-Nibble SIMD 系统化 FEC（`fearless_simd`）将 5–15% 单路径丢包恢复延迟降至 0 RTT。

## 正确性与性能验收

- **正确性测试**：BBRv3 ACK 压缩公平性仿真、RTO/PTO 尾部丢包恢复、GRO 多分片含单坏包隔离、乱序大消息（>16 MiB）流式交付、跨回绕序列号边界测试。
- **性能基准**：`bbb_bench` `QioMpMux` 多会话（$M \in \{1, 16, 64, 256\}$）吞吐与尾延迟对比；`mpath-obfs` 零拷贝吞吐对比；`mpath-sim` 高损（10% loss / 100 ms RTT）WAN 吞吐与首帧恢复时间对比，目标全指标显著优于优化前基线及 `rsync`。
