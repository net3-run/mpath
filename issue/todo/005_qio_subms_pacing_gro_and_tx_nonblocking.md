# 005 `qio` 亚毫秒 Pacing、`UDP_GRO`/`recvmmsg` 批处理与无阻塞 TX 调度

状态：In Progress（`mpath-qio` 无阻塞并发 TX、能力位与 `with_mtu` 已合入；`qio` 侧亚毫秒定时与 `UdpRecvBatch` 分段待跟进）
前置依赖：`003`, `004`

## 待解决问题

1. **1 ms 时间轮量化锁死单流 Pacing 上限**：
   - `mpath-core` 设定 `PACING_WAKE_FLOOR = 150µs`，但 `/home/winix/rs/io/qio/qio_exec/src/timer.rs` 的 `TimerWheel` 基础刻度为 `NS_PER_TICK = 1_000_000`（1 ms）且向上取整；叠加 `DEFAULT_BURST_BYTE_MAX = 32 KiB`，单条高速路径在无 ACK 提前唤醒时吞吐被硬锁在 ~32 MB/s（~256 Mbps），且 1 ms 突发易被浅桶 ISP policer 误杀。
   - **方案**：
     - 在 `qio` 侧为高频短定时增加亚毫秒高精度唤醒能力（例如 `io_uring` `IORING_OP_TIMEOUT` 纳秒级定时或 Linux `SO_TXTIME` 配合 pacing 时间戳队列，macOS/epoll 对应高分桶队列）。
     - 结合高速链路带宽自适应放宽单次突发平滑窗口并降低唤醒频率，消除百微秒空转与毫秒级人为台阶。
2. **未启用 `UDP_GRO` 与 `qio_udp::UdpRecvBatch`/`UdpSendBatch` 最大批处理**：
   - `qio_uring/src/udp.rs` 已内置 `UDP_GRO` 支持，`qio_udp::BATCH_CAP = 64`；当前 `mpath-qio/src/udp.rs` 未开启 `set_gro(true)` 且 `QioUdpLink::from_sock` 漏设 `BATCH_SEND`/`BATCH_RECV`/`IPV6`/`ECN` 能力位。
   - `driver.rs` 先等单包 `recv_from().await` 再抽干 16 包，GSO 仅 `GSO_SEG_MAX = 8` / `11_200 B`。应全量迁移为 `UdpRecvBatch`（至多 64 包合并唤醒）+ `UDP_GRO` 分段切分 + 至多 64 KiB GSO 批量卸载。
   - 在 `/home/winix/rs/io/qio` 的 `qio_udp::UdpSock` 补齐 `from_std_with_cfg` 与 `set_ttl`，移除 `mpath-qio` 对 `libc` 的直接 `setsockopt` 重复实现。
3. **消除跨路径 TX `await` 队头阻塞**：
   - `Core::drive` 目前串行 `for path_id { self.flush_path_queue(...).await }`，任意一条慢 TCP 或满队列 UDP 回 fallback `.await` 时会冻结其余全部路径收发、ACK 与定时器。
   - **方案**：非阻塞 `try_send_*` 优先直出；遇到 EAGAIN 的路径交由每路径轻量 TX 任务或就绪等待集异步通知，绝不阻塞主驱动循环。

## 验收标准

- `/home/winix/rs/io/qio` 与 `/home/winix/rs/net/mpath` 双仓 `./sh/clippy.sh` 与 `./test.sh` 全通。
- 本机 loopback 与受限 100ms WAN 仿真下，单核能持续驱动 >=1–5 Gbps pacing 输出无 1 ms 阶梯断流且 CPU 占用明显下降。
