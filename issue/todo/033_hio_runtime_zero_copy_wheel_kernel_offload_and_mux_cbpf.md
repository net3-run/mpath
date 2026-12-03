# Issue 033: `mpath-hio` / `hio` 零拷贝池化切片、$O(1)$ 时间轮、内核硬件卸载与 `SO_REUSEPORT` cBPF 多核导流

状态：阻塞（外部 `/Users/z/rs/io/hio` 正被并行会话修改，未改动）
优先级：P0
依赖：`031`、`032`
正交修改范围：`/home/winix/rs/io/hio/`、`mpath-hio/`

## 竞品与学术论文对标

- 竞品：`../tquic` / `../quiche`（`UDP_GRO` 切片 + `UDP_SEGMENT` GSO + `recvmmsg`/`sendmmsg` 批量零拷贝）、`../noq`（`quinn-udp` ECN + GSO + GRO 真实能力探测）、Cloudflare `quiche` + Linux `SO_TXTIME` (`fq`/`etf` 硬件 EDT 整形) 与 `SO_ATTACH_REUSEPORT_CBPF`（L7 连接 ID 多核精确路由）。
- `hio` 底座能力盘点：复用并完善 `/home/winix/rs/io/hio` 的 `hio_uring::{bufring, recvm, udp, net}`、`hio_exec::TimerWheel`、`hio_buf::BufPool`、`hio_tcp::OwnedReadHalf::fill_buf` (`AsyncReadManaged`) 及 `DriverCfg` (`fixed_fd_cap`/`napi`)。

## 问题剖析与 SOTA 优化方案

### 1. `[P0]` 修复 `OwnedBuf::prepend` 静默崩溃隐患与内核能力/系统调用三大即时性能缺陷

- **隐患 — `mpath-hio/src/slab.rs:276-283`**：`OwnedBuf::prepend` 使用 `.expect("SlabPage prepend length overflow")` 和 `assert!(new_len <= self.capacity())`。因工作区开启 `panic = "immediate-abort"`（`Cargo.toml:54`），外部或仿真注入接近 `SLAB_CAP` 且 headroom 不足的包会直接静默硬崩溃。应改为返回 `Result`/`bool` 并在链路层入口严格截断/校验负载上限 `<= SLAB_CAP - OBFS_AEAD_HDR_LEN`。
- **假阳性 `UDP_GRO` — `hio_uring/src/udp.rs:1147-1161`、`mpath-hio/src/udp.rs:45-48, 64-66`、`pump.rs:266-270, 291-294`**：`hio_uring` `set_gro(true)` 吞掉 `ENOPROTOOPT | EOPNOTSUPP` 返回 `Ok(())`，使 `mpath-hio` 在无 GRO 内核上仍错误开启 `LinkCaps::GRO`，导致每 socket 申请 64 KiB `SizeClass::K64` 且将 `mmsg_batch` 从 64 砍至 8（**32× 内存浪费 + 8× 批处理降级**）。修复：在 `hio` 将 `set_gro(&self, bool) -> IoResult<bool>` 改为返回内核真实开启状态（或 `getsockopt(UDP_GRO)` 回读），仅 `Ok(true)` 时置 `LinkCaps::GRO`。
- **多余 `getpeername()` — `hio_uring/src/udp.rs:1740`、`hio_posix/src/net_ext.rs:232`、`mpath-hio/src/udp.rs:330`**：`UringSock` 缺失 `cached_peer`，每次 `try_send_gso` 都执行一次 `libc::getpeername()`（每次 GSO 突发多 1 次 syscall）。修复：在 `UringSock` 新增 `cached_peer: Cell<Option<SocketAddr>>`（`connect()` 更新、`try_send_gso` 优先用显式 `dst` 或缓存地址）。
- **TX ECN 死置位 — `mpath-hio/src/udp.rs:58-60`**：硬编码 `sock.set_tos_ecn(0)`（`Not-ECT`）却置 `LinkCaps::ECN`，路由器永不打标。修复：切换初始 `ECT(0)`（`0x02`）并支持上层 `032` ECN 黑洞验证失败时调用 `set_ecn(false)` 回退 `0`，补齐 IPv6 `IPV6_TCLASS`/`IPV6_RECVTCLASS` 对等验证。

### 2. `[P0]` 全链路零拷贝：消除 `rx_arena` 整载拷贝、TCP 4 次拷贝与 `driver.rs` Datagram 漂移

- **现状与剖析**：
  - 因 `hio_buf::PooledBuf::freeze()`（`hio_buf/src/pool.rs:853-877`）返回 `!Send` `LocalBuf` 并每次堆配 `Box::new(PooledShared)`，UDP/GRO RX 收到明文后必须从 `SlabPage` 整包 `memcpy` 到 `rx_arena: BytesMut` 再 `split().freeze()`（`mpath-hio/src/driver.rs:366-380`、`mux.rs:355-374`）；且 `driver.rs:367` 遗漏 `PacketKind::Datagram`（仅处理 `Data`）导致数据报在 `mpath-core` 多拷贝 1 次。
  - `TcpLink`（`mpath-hio/src/tcp.rs:63-68, 198-295`）RX 历经 4 次拷贝（socket -> `rx_scratch` -> `rx_buf` + `copy_within` -> `SlabPage` -> `rx_arena`），TX 每次帧头分配 `Box<[u8; 2]>` + 无 `writev` 合并，完全闲置 `hio_tcp` 现成的 `AsyncReadManaged`（`OP_RECV` + `PbufRing`）与 `write_zc`（`OP_SEND_ZC`）。
- **SOTA 方案（严格遵守 `mpath` `clippy.toml` 无原子约束）**：
  - 在 **`/home/winix/rs/io/hio/hio_buf`** 内部封装跨核无锁/原子回收的 `Send` 池化切片 `SharedPooledBytes`（实现 `bytes::Bytes::from_owner` trait）：页表/槽位头部携带跨核无锁 MPSC 归还链表与引用计数，同核释放直回本地 `free_li`，跨核释放入归还链表由所属核 tick 批回收。`mpath-hio` 仅持有安全的 `bytes::Bytes`，100% 零 `Arc`/`Atomic*` 违例，44 段 GRO 超包共享单个页 owner + `Bytes::slice` 零拷贝直交 `mpath-core` / `MpShardHandle`！
  - 立即补齐 `driver.rs:367` 对 `PacketKind::Datagram` 的零额外拷贝分支。
  - 重构 `TcpLink`：RX 直接通过 `hio_tcp::OwnedReadHalf::fill_buf`/`consume` 消费 `PbufRing` 托管缓冲消除 `rx_scratch`/`rx_buf`；TX 声明 `tx_headroom() = 2` 原地前写 `u16_be` 长度（删 `Box<[u8; 2]>`），合并多帧 `writev` 及大块 `write_zc`，并在 `hio` 增加 `TCP_QUICKACK` 支持。

### 3. `[P0]` `HioMpMux` `BinaryHeap` ($O(\log M)$ + tombstone 尖刺) 替换为 $O(1)$ 位图时间轮

- **现状与剖析**：`mpath-hio/src/mux.rs:64-69, 390, 425-492, 819` 为每个会话更新堆入 `BinaryHeap<Reverse<TimerNode>>`，旧节点残余 tombstone 膨胀至 `4M + 256` 后执行 `compact_timer_heap` 造成 $O(M \log M)$ 尖刺。而 `hio_exec/src/timer.rs:334` 已存在 4 KiB 4 级 64-bit 位图分层时间轮。
- **SOTA 方案**：在 `hio_exec`（通过 `hio::time` 导出）抽取无 `Waker` 的侵入/索引版 **`KeyedTimerWheel<K>`**（`upsert(slot, deadline)` / `cancel(slot)` / `pop_expired(now)` / `next_deadline()` 全部 $O(1)$）；`HioMpMux` 热路径改为紧凑 `slot_idx: u32` 数组配合 `KeyedTimerWheel<u32>`，彻底消除 `timer_gen`、tombstone 堆与重整尖刺。

### 4. `[P1]` `HioMpMux` GRO 44× 查找消除与 `SO_REUSEPORT` cBPF `wire_sid` 多核线性扩展

- **现状**：`handle_inbound_udp`（`mux.rs:626-699`）对 44 段 GRO 超包在循环内重复执行 44 次 `entry_map` 借用哈希 + 44 次 `Rc::clone` + 44 次 `udp_path_map` 28B 键查找 + 44 次 `rx_arena` 借用；且 `bind_reuse_port`（`udp.rs:108`）无法在多核下按 `wire_sid` 定向，漫游/多路径必跨核错乱。
- **SOTA 方案**：
  1. `handle_inbound_udp` 缓存 `(last_sid, last_path_id)`，借用 `&Rc<HioUdpLink>` 并在循环外借用一次处理链，使连续同会话 GRO 段 44 次查找降为 **1 次**。
  2. 在 `hio`（`hio_posix`/`hio_uring`/`hio_udp`）添加 `SockOpt::attach_reuseport_cbpf(&[libc::sock_filter])`；`HioMpMux` 注入约 10 条指令的 cBPF 程序读取 UDP payload 前 8B `wire_sid` 折叠取模至对应核，保证 NAT 源端口切换与多路径 100% 稳定落核无跨核锁竞争。

### 5. `[P1]` `hio` 内核硬件卸载补全与 `DriverCfg` 高性能特性激活

- **现状**：
  - `hio` 未开放 `PbufRing` 给 `udp`（无 UDP `IORING_OP_RECVMSG` + `IORING_RECV_MULTISHOT`）；缺 `OP_SENDMSG_ZC = 53`（`hio_uring/src/uring/abi.rs:25-88`）；缺多目标批量 `try_send_mmsg_to`；缺 `SO_TXTIME`/`SCM_TXTIME` 导致 `mpath-cc` 的精确 EDT `next_send_ns` 被卡死在 `SPIN_FLOOR = 150 µs`（`driver.rs:37,863`、`mux.rs:48,797,1355`），10 Gbps 唤醒单次放行 187 KB 突发。
  - 全局均使用 `DriverCfg::new()` 默认值，导致 `hio_trait/src/driver.rs:211-221` 已写好的 **`fixed_fd_cap` (`IORING_REGISTER_FILES`)** 与 **`napi` (`IORING_REGISTER_NAPI`)** 全部关闭；`driver.rs:819` 关闭时硬睡 200 µs 而非 `sock.close().await`。
- **SOTA 方案**：
  - 在 `mpath-hio` 提供 `mux_driver_cfg()` 默认启用 `fixed_fd_cap: 1024`、`sq_cap: 1024` 与按需 `napi`/`net_busy_poll_us`；将 `driver.rs:819` 200 µs 盲等改为 `sock.close().await`。
  - 扩展 `hio`：开放 `PbufRing` 到 `udp` 支撑 `OP_RECVMSG` + `IORING_RECV_MULTISHOT`（`io_uring_recvmsg_out` 解析源地址 + CMSG ECN/GRO）；加入 `OP_SENDMSG_ZC` 用于大 GSO 突发（`>= 8 KiB`）；实现多目标 `try_send_mmsg_to`；增加 `set_txtime` + `send_gso_at(..., txtime_ns)`（`SCM_TXTIME` 交 Linux `fq` 硬件按纳秒平滑整形，用户态突发容忍度放宽至 1–2 ms 大幅降唤醒）。

### 6. `[P1]` 修复漫游路径上限耗尽、`MpShardHandle` 唤醒风暴及 `driver`/`mux` 漂移合并

- **缺陷修复**：
  - `driver.rs:668` `add_punched_path` 在达到 `PATH_MAX = 32` 时不再永久报错 `NoPath`，改为淘汰失活最久路径、中止其 `rx_task` 并关闭旧 fd 复用槽位（支撑 `036` 无限次漫游）。
  - 修复 `mux.rs:786-789` `pending_chunk.is_some()` 漏调 `deliver_chunk_li()`、修复 `mux.rs:1473` TCP RX 硬编码 `2048`（改按 `link.meta().mtu` 与帧上限取最大值）。
- **唤醒合并与去重**：
  - 跨线程通道 `MpShardHandle` 通过在 **`hio` (`hio_chan`) 内置合并唤醒原语**（如 `coalesce_wake` 标志封装在 `hio_chan` 内部，保证 **`mpath-hio` 不直接触碰任何 `Atomic*`/`Arc` 违禁类型**）使单批 100 帧仅触发 1 次 `sig_tx` 唤醒；同时为同线程调用者提供 `!Send` `LocalShardHandle`（`Rc<Cell<bool>>` + `Rc<RefCell<VecDeque>>`）实现 0 原子/0 通道开销。
  - 抽取 `driver.rs`（898 L）与 `mux.rs`（1616 L）共同的 `SessionDriveCore`（消除 ~400 行重复逻辑与未来漂移）；粗粒度定时器与看门狗改用 `coarsetime` 减少 `Instant::now()`（`mux.rs:1500` 等）；拆分 `mux/` 与 `driver/` 目录模块，删除 `slab.rs:354` 空壳 `LocalSlabPool::put`，清洗 `pop_expired_timers`/`spawn_mux_tasks` 复数命名。

## 正确性与性能验收

- **正确性测试**：
  1. `OwnedBuf::prepend` 越界不再 panic/abort 测试；`set_gro` 在禁用 GRO 环境下准确返回 `false`。
  2. 连续漫游 40 次（超出 `PATH_MAX = 32`）全部成功且进程打开 fd 数恒定。
  3. 8 核 `SO_REUSEPORT` cBPF 多核压测下 NAT 源端口切换 0 跨核失序、0 锁竞争。
  4. `fq_codel`/`ecn` 网络仿真下发送端 `ECT(0)` 标记与黑洞 $\le 2\text{ PTO}$ 回退测试。
- **性能基准**：
  - 无 GRO 环境单 socket RX 池 RSS 降低 **~96%**（512 KiB -> 128 KiB），`recvmmsg` 平均批量 `>= 32`。
  - `strace -c` 下 100k 次 GSO 发送 `getpeername` 调用数 **`100,000 -> 0`**，小突发 CPU 降 **15%–25%**。
  - 10 Gbps 回环 benchmark：UDP/GRO RX `memcpy` 归零（CPU `-20%–35%`）；TCP 单流吞吐 **`+40%+`**；10,000 会话 × 100k/s 定时更新 P99.9 tick 延迟从 >2 ms 降至 **`< 50 µs`**；`SO_TXTIME` 下包间隔抖动降 **>90%**；单批 100 帧写 `sig_tx` 唤醒 `100 -> 1`；8 核 cBPF 吞吐扩展 **`> 6.5×`**。

## 代码规范与工程门禁

- 严格分离边界：任何必要的原子引用计数/无锁回收原语均封装在 `/home/winix/rs/io/hio`，确保 `mpath-hio` 下 `./sh/clippy.sh` 严格满足 `clippy.toml`（零 `Arc`/`Atomic*`/`Mutex`/`allow`）。
- `hio` 修改同步通过 `cargo test -p hio_trait -p hio_buf -p hio_exec -p hio_uring -p hio_posix -p hio_udp -p hio --all-features`，`mpath` 通过 `./test.sh` 与 `cargo shear`。

## 本轮说明（2026-11-28）

`hio` 仓库同时被另一会话持续编辑（工作区存在未提交改动、编译状态不稳定），本轮不修改外部 `hio`，`mpath-hio` 只保留上游 API 变更的适配修复（`UdpError`/`TcpError` 映射）。待外部改动收敛后再执行本单。

## loop round 1（子代理 feat/loop-hio，2026-11-28）

- `OwnedBuf::prepend` 改为返回 `bool`：`SlabPage` headroom 不足拒绝前缀且不改缓冲，`copy_from` 超长截断不再 abort（`panic = immediate-abort` 下的静默崩溃消除）；`mpath-obfs` seal 与 `mpath-sim` RelayLink 映射为 `MsgTooLarge`；新增 `slab_page_prepend_overflow_is_rejected`。
- `HioMpMux` 新增 `UdpRx`/`UdpSegRx`：一次 `entry_map` 借用 + 一次 `udp_path_map` 解析覆盖整段 44 段 GRO，`_bytes` 与 `SlabPage` 两条路径同改，保持零拷贝。
- TCP mux RX 页容量由 `obfs_rx_cap(mtu) = mtu + OBFS_HDR_LEN`（下限 attach 帧）推导，移除硬编码 2048。
- `pending_chunk` 在通道可写时立即 `deliver_chunk_li()`，仅仍阻塞才回退 spin 定时器。
- 未完成：`PATH_MAX` 路径淘汰需要先给 `mpath-core` 增加路径槽位替换/移除 API（下一轮 core 车道）。

## 后续进展（`feat/r6-hio-obfs`）

- 拆分 `mpath-hio/src/` 大文件为内聚子模块：`driver/{mod,path,rx,session}.rs`、`pump/{mod,rx,tx}.rs`、`mux/{mod,attach,entry,inner,rx,task,wheel}.rs` 及共用 `session_drive.rs`（全仓源文件 `<= 541` 行，零 `allow`/`expect`/内联 `#[cfg(test)]`）。
- 零拷贝与卸载路径补全：
  - `pump/rx.rs` `reorder_by_buf_idx` 配合 `RxMeta::head`/`buf_idx` 在 `driver` 与 `mux` 端全链路零 `copy_within`；`LinkCaps::GRO` 直接路由至免清零 `LocalSlabPool` `SlabPage` 避免每包 64 KiB `BytesMut` 分配清零。
  - `HioUdpLink` 启用默认 `ECN_ECT0` 与 `set_ecn(bool)`，经 `session_drive` 下推 `on_datagram_ecn` / `on_datagram_bytes_ecn` 至 `mpath-core`。
  - `mux/wheel.rs` 以无 `unsafe` 4 级 × 64-bit 位图 `MuxTimerWheel`（125 µs 刻度 + 栈数组回绕重排）替代 `BinaryHeap` 消除 tombstone 与堆抖动；提供 `mux_driver_cfg()`（`sq_cap = 1024`, `fixed_fd_cap = 1024`）与 `mux_runtime_builder()`。
  - `driver/path.rs` `add_punched_path` 与 `mux/entry.rs` `route_udp` 在 `path_max` 处调用 `retire_stale_path` + `add_path_at` 中止旧 `rx_task`、回收槽位与 OS fd，修复 `attach_udp_link` 淘汰残包误路由与关闭阶段轮询盲等（改为等待任务计数清零 + `yield_now`）。
- 实测：`hio_hotpath --quick` 测得 `wheel_10k_upsert_and_expire` **111.67 µs（89.55 Melem/s）**、`slab_reserve_seal_open_head_1380b` **148.04 ns（8.68 GiB/s）**；新增 42 次连续漫游恒定 fd 测试、`MuxTimerWheel` BTreeMap 对拍（含跨越 `WHEEL_SPAN`）及 ECN 开关测试全部通过。

## loop round 7（2026-11-29，`feat/r7-core-term-perf`）

- **TCP attach 预留竞态修复**：入站 TCP attach 在发送 ACK 前 `try_reserve_tcp_slot` 预留槽位，但等待 ACK 发送期间并发 UDP 漫游仍按 `path_li_len() < path_max` 追加路径，可能导致 ACK 已回却 `attach_tcp_path` 返回 `None`。现在 `register_udp_path_with_id` / `route_udp` 的追加条件都计入 `tcp_reserved`；入站侧在同一个 `entry_map` 借用内调用 `attach_tcp_path_reserved`（先消费预留再插入），`TcpSlotGuard` 增加 `armed` 标志避免二次递减；拨号侧 `attach_tcp_path` 同样尊重预留。
- **回归测试**：`mux_tcp_attach_at_path_capacity_preserves_udp_path` 在 `path_max = 1` 时拒绝新 TCP 路径、失败后 UDP 仍可收发，并在会话关闭后拒绝复活旧 `session_id`。
- **外部 `hio` 状态说明（`44bf8d0` 验证时）**：外部 `/Users/z/rs/io/hio/hio_uring/src/uring/ring.rs:21` 存在并行会话留下的未提交语法错误（`use libc::{c_int::MAX, off_t};`），暂时阻塞 `c1` Linux 上 `hio_uring` 与 `mpath-hio` 全量验证；需待外部 `io/hio` 收敛后重跑 `c1` 的 `hio_hotpath` `UDP_SEGMENT` GSO 实测。
