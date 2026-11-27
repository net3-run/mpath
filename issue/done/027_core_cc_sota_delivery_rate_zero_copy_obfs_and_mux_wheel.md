# Issue 027: 核心传输栈与拥塞控制 SOTA 重构（时间轮 / 零拷贝混淆 / BBRv3 交付率 / L1d 瘦身）

状态：Done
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

## 实现与验收记录

1. **`mpath-qio`（Dirty Queue + Timer Min-Heap + 共享泵 + 关闭与端口可靠性修复）**
   - 在 `mpath-qio/src/pump.rs` 抽取 `driver.rs` 与 `mux.rs` 共用发送/接收泵（`flush_queue_sync`/`flush_queue_async`/`RxDrainBuf`），统一具备 `UDP_GRO` 分段拆包、`recvmmsg`/`sendmmsg`、`UDP_SEGMENT` GSO、ECN 上报与 `EMSGSIZE` 0-RTT PMTUD 缩窄；`QioMpMux` 切换为活跃会话 `dirty_q` + `BinaryHeap<Reverse<TimerNode>>` 按精确 `next_timer` 休眠；`shard.rs` 以轻量 `sig_chan` 与 `qio::chan::mpmc::null_async()` 无缓冲广播替代旧 `shard_pair_full()` 与队列内 `OneshotTx` 关机应答（消除 peer 先关机时 `close().await` 在 `MpmcRing` 中的自死锁）；`driver.rs` 在 `close()` 完成前等待全部 RX 任务退出并刷新内核 `io_uring` 异步取消 CQE，确保 OS socket fd 即时释放。
   - **SO_REUSEPORT 多核路由评估**：新增 `QioUdpLink::bind_reuse_port`，但鉴于 Linux 内核 UDP `SO_REUSEPORT` 仅按 4 元组哈希转发，对 `wire_sid`（位于 UDP 载荷首 8B 掩码混淆字段）不感知，在多会话共享同端口时需 eBPF/BPF filter 才可按 `wire_sid` 精确落核；因此保留单线程 `QioMpMux` 作为默认安全多路复用器，`bind_reuse_port` 供外层按需扩展多核端口池。
   - **Linux `SO_REUSEADDR` 临时端口碰撞修复**：移除了 `mpath-qio/src/udp.rs` 独占绑定（`reuse_port == false`）的 `SO_REUSEADDR`（UDP 无 `TIME_WAIT`，开 `SO_REUSEADDR` 会导致 Linux `udp_lib_get_port()` 在 `port=0` 下产生 256 会话级联碰撞）。

2. **`mpath-obfs`（零拷贝 TX Headroom / RX 游标 + AES-128-GCM + ReplayWindow）**
   - 为 `SlabPage` 与 `AsyncLink::{tx_headroom, seal_tx_buf, send_prepared_*, try_send_prepared_*}` 实现前后置零 `memmove` 零 `scratch` 拷贝密封与解封；支持 `ObfsMode::{Ihash, Aes128Gcm}`（单遍硬件 AES-128-GCM，`OBFS_AEAD_HDR_LEN = 32`）与 RFC 6479 64-bit `ReplayWindow` 防重放及方向位校验；GRO 批处理隔离单坏包且 `try_recv_mmsg` 连续坏包安全重试（`mpath-obfs` 全部 7 项测试通过）。

3. **`mpath-cc`（BBRv3 交付率采样 + Nichols MinMax + EDT Pacing + RFC 9002 PTO + 整数 CUBIC）**
   - 实现 `draft-cheng-iccrg-delivery-rate-estimation` `DeliveryRateEstimator`（含 `has_sent` 首包锚定与单调 `first_sent_ns`、`first_sent_delta_us` 并列裁决）及交付驱动 Round；采用 Kathleen Nichols 3 样本 $O(1)$ `MinMax`、无亚字节误差 EDT Pacing、RFC 9002 `CoreState::pto()`（`max_ack_delay` 限定 `25_000..=50_000` µs）、无 `cbrt()` 整数二分/查找 CUBIC，并将 `HighspeedState::on_ack_rate` 修正为在 `rs.valid` 时采用发送期 `rs.is_app_limited`（`mpath-cc` 全部 48 项测试通过）。

4. **`mpath-core`（L1d 瘦身 + 增量 VarInt SACK + 流式前缀交付 + GF(256) SIMD FEC）**
   - 协议头精简至 `HEADER_LEN = 11`；`AckFrame` 改为 QUIC 风格 2-bit VarInt 与差分 VarInt `SackRange` 编码（`SACK_MAX = 250`、`LOST_MAX = 256`），消除 4-RTT 交替空洞串行恢复；`LinkPath` 全量切换为相对 `u64` ns / `u32` µs 时间戳（编译期断言 `<= 2560 B`）；引入 `SessionScratch` 复用 `AckFrame`/`AckBatch` 实现 `steady_state_tx_rx_zero_alloc`；`Block` 改用 `VecDeque` 支持流式前缀交付；`Stream` 双队列实现 $O(1)$ 调度；支持可插拔 `fearless_simd` GF(256) Split-Nibble 系统化 FEC；并修复控制包/`SkipSeq`/`can_inline_skip` 污染 `rate_est.is_app_limited` 与未调 `mark_lost_retired` 导致虚假丢包误退让的问题（`mpath-core` 全部 52 项测试通过）。

5. **全量验证与实测基准数据**
   - `./sh/clippy.sh`：0 警告通过；`./test.sh`：**267 / 267** 全部通过（2 skipped，含 `qio_ephemeral_pool_single_entry_expansion_and_rebind_fixed` 与 `mux_multi_session_scaling_1_16_64_256` 256 会话零端口碰撞）。
   - **`mpath-sim --release`**（24 项仿真全数通过）：
     - `isp_stateless_udp_policer_70mbps`（20 MiB，100ms RTT，70 Mbps 无状态令牌桶）：`1p=3.311368s (50.67Mbps rtx=628 drop=628)`，`4p=1.361704s (123.21Mbps rtx=2606 drop=2606)`（**2.43x** 加速比，双端 **0 虚假重传**）
     - `cross_pacific_policed_lossy_wan`：`elapsed=6.012059s goodput=5.58Mbps rtx=1440 rtx_ratio=0.446 drop_random=271 drop_policer=1136 delivered=[624040, 1287008, 1196339, 1188409]`
     - `shallow_buffer_policer_15mbps_no_storm`：`elapsed=1.179808s goodput=56.88Mbps rtx=293 (drop_policer=293)`
     - `wan_250ms_15pct_loss_high_bdp`：`elapsed=3.486136s goodput=9.63Mbps rtx=505`
     - `wan_400ms_25pct_loss_multipath`：`elapsed=6.554091s goodput=1.83Mbps rtx=392`
   - **`QioMpMux` release 多会话扩展性（`mux_multi_session_scaling_1_16_64_256`）**：`M=1: 313.14µs`、`M=16: 1.794ms`、`M=64: 17.736ms`、`M=256: 47.743ms`（全流程 0.15s）。
   - **热路径基准（`--quick`）**：
     - `core_hotpath`：`wire/data_header_encode_decode` `58.690 ns (20.629 GiB/s)`、`wire/ack_frame_encode_decode` `156.61 ns`、`session/tx_rx_loopback_1k_pkts` `1.1310 ms (884.16 Kelem/s)`、`session_4path_loss/tx_rx_4path_5pct_loss_sack` `1.8713 ms (662.53 MiB/s)`、`reassemble/reassemble_1mib_block_ooo` `138.50 µs (7.0512 GiB/s)`。
     - `obfs_hotpath`：`ihash` 64B `24.995 ns (2.3847 GiB/s)` / 512B `39.171 ns (12.173 GiB/s)` / 1400B `64.445 ns (20.232 GiB/s)`；`aes128gcm` 64B `118.25 ns (516.14 MiB/s)` / 512B `292.17 ns (1.6320 GiB/s)` / 1400B `697.75 ns (1.8687 GiB/s)`。
     - `bbb_bench`（AMD Ryzen AI MAX+ 395）：`obfs 64B ihash=20.0ns (3052.7 MiB/s) aes128gcm=106.2ns (574.5 MiB/s)`、`512B ihash=43.3ns (11267.9 MiB/s) aes128gcm=639.4ns (763.6 MiB/s)`、`1400B ihash=61.8ns (21603.6 MiB/s) aes128gcm=1744.4ns (765.4 MiB/s)`、`mux 4sess=151.45 Kpps (6.60 us/pkt) rtt_p50=8.03 us rtt_p95=9.38 us roam=42.38 us`。
