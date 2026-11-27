# 005 `qio` 亚毫秒 Pacing、`UDP_GRO`/`recvmmsg` 批处理与无阻塞 TX 调度

状态：Done
前置依赖：`003`, `004`

## 已实现方案与变更

1. **亚毫秒时间轮与 `qio::RuntimeBuilder::tick_ns`**：
   - 在 `/home/winix/rs/io/qio` 暴露 `CoreContext::with_now_and_tick_ns`、`ExecutorWithClock::{with_tick_ns, with_clock_and_tick_ns}` 与 `RuntimeBuilder::tick_ns(u64)`（提交 `76864f2`，`1253/1253` 全通），驱动 `TimerWheel::with_tick_ns(now_ns, 125_000)` 配合 `io_uring` / `epoll_pwait2` 纳秒级等待。
   - `msync/src/pipeline/mod.rs` 构建 runtime 默认启用 `125_000 ns`（`125 µs`），`mpath-qio/src/driver.rs` 将 `SPIN_FLOOR` 下调至 `150 µs`，彻底打破 1 ms 节拍台阶上限。
2. **复用 `qio_udp` 底层接口并启用 `UDP_GRO` 与 64 批处理**：
   - 删除 `mpath-qio/src/udp.rs` 中 50+ 行 `unsafe { libc::setsockopt(...) }`（`tune_std_udp`），改为直接调用 `UdpSock::from_std_with_cfg`；通过 `UdpSock::set_ttl` 暴露 `QioUdpLink::set_ttl` 并接入 `PunchHost::set_ttl` / `QioPunchHost`。
   - `mpath-link` 新增 `LinkCaps::GRO`、`RxMeta { len, src, gso_seg, ecn }` 与 `AsyncLink::recv_meta_from`；`QioUdpLink` 在 Linux 自动开启 `sock.set_gro(true)`，RX 分配 `SizeClass::K64`（64 KiB）页并通过 `UdpRecvBatch` + `try_recv_slice_batch` 获取分段元数据，在 `driver.rs` 的 `drain_inbox` 按 `gso_seg` 切分逐包入队。
   - 统一提升批处理与 offload 规格：`RX_MMSG_BATCH = 64`、`TX_MMSG_BATCH = 64`、`RX_DRAIN_MAX = 64`、`GSO_SEG_MAX = 44`、`GSO_BYTE_MAX = 64_000`。
3. **跨路径无阻塞 TX 调度与 `qio::watch` 目录监听**：
   - `mpath-qio/src/driver.rs` 每路径独立异步 `spawn_tx_flush`（含 `OrStop` 与 `tx_close_deadline`）避免慢链路拖死其余路径与 `close()`。
   - `msync/src/runner/watch.rs` 迁移至 `qio::watch`（`dir_watch_open`/`dir_watch_next`/`dir_watch_close`）异步事件监听（超目录上限时退化为安全定时器），消除 200 ms 空转轮询。

## 验收结果

- `/home/winix/rs/io/qio`：`./sh/clippy.sh && ./test.sh` 全通（`1253 passed, 2 skipped`）。
- `/home/winix/rs/net/mpath`：`./sh/clippy.sh && ./test.sh` 全通，含 `qio_gro_split_and_subms_runtime` 实测 GRO 合并包切分与 125µs 亚毫秒传输闭环。
