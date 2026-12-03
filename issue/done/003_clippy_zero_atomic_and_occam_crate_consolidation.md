# 003 全工作区 `clippy.toml` 零原子/零锁门禁与奥卡姆剃刀 Crate 合并

状态：Done（P0，Wave 1 已完成）
前置依赖：`002`

## 目标

1. 全工作区引入 `/home/winix/rs/io/hio/clippy.toml` 的 `disallowed-types` 完整封禁清单与 `[workspace.lints]` 严格指针/unsafe 规范，在编译期锁死 Thread-Per-Core 零共享原语架构。
2. 统一 workspace 依赖 `ihash = "0.2.3"`，移除 `Cargo.lock` 双版本 `ihash 0.1.2`/`0.2.3` 分裂；删除单行冗余依赖 `b3_tree`。
3. 贯彻奥卡姆剃刀原则，合并过度拆分的微 crate（18 个底层/仿真 crate 收敛为 7 个）并清理全部死代码与冗余 `Arc`/`Atomic*`/`OnceLock`/`Mutex`。

## Crate 合并与清理清单

1. **删除 `mpath-link-udp/`**（0 生产调用方）：同时删除 `mpath-link` 中仅服务它的同步 trait `DatagramLink`、`LinkFactory`、`PollFd` 及 `LinkRecvMeta`/`RxSlot`。
2. **合并拥塞控制 6 crate -> `mpath-cc/`**：删除 `mpath-cc-{balanced,fixed,highspeed,smooth,mix}`，将算法合入 `mpath-cc/src/`；将 `CoreState` 提升至 `struct Congestion { core: CoreState, algo: AlgoState }` 外层以消除热路径 4 路分支并缩小状态体；删去死 trait `CcAlgorithm`、巨型宏 `impl_core_accessor!`/`impl_cc_algorithm!`、死 wire 编解码 `AckSample`/`LossSample` 与 `EPOCH: OnceLock<Instant>`；`tests/alloc.rs` 改用 `thread_local! Cell` 零原子计数。
3. **合并打洞 4 crate -> `mpath-punch/`**：将 `mpath-punch-{cone,sym,tcp}` 合入 `mpath-punch/src/{cone,sym,tcp}.rs`，删除死常量 `MSG_PUNCH_GLARE_ACK`/`MSG_PUNCH_FALLBACK_RELAY`。
4. **合并 `mpath-link-tcp/` -> `mpath-hio/src/tcp.rs`**：消除单独封装 `hio::tcp` 的 230 行微 crate。
5. **合并仿真与中继 3 crate -> `mpath-sim/` (`publish = false`)**：将 `mpath-link-relay/`、`mpath-sim-net/`、`mpath-sim-case/` 合并为 `mpath-sim/`。

## 零原子/零锁重构范围

- **`mpath-hio`**：消除 `ConnView`/`MpShardHandle` 的 `wire_rate_bps: Arc<AtomicU64>`（随 `ChunkTx`/`ChunkRx` 捎带速率至 `MpShardHandle` `Cell<u64>`）；本核 RX 唤醒由跨核 `mpsc` 改为 `Rc<hio::sync::Notify>`；`WaitEst` 改用 `hio::sync::Notify`。
- **`mpath-ssh`**：`NEXT_CHAN_ID: AtomicU32` 改为 `SshClient.next_chan_id: Cell<u32>`；移除 `SshControlChannel`/`StdioControlChannel` 无效 `Rc` 及死字段 `prelude_done`，修复 `recv()` 分段持锁导致的帧撕裂风险；`cipher.rs` 预缓存 `Aes256Gcm`/`Aes128Gcm` 实例避免逐包重建密钥调度表。
- **`msync`**：Core 0 全量 `Arc<[ChunkMeta]>` -> `Rc<[ChunkMeta]>` + worker 单所有权 `Box<[ChunkMeta]>`；`empty_chunk_li()` 改为 `thread_local! Rc`；删除 `BuildDelta` 与 `run_baseline_delete` 跨核往返（全部内联在 Core 0 执行）；`ComputePool` 删除 `Arc<AtomicU64>`/`Arc<AtomicUsize>`/`FlightGuard` 与竞争性 MPMC，改为 per-worker `hio::chan::spsc` 并行分发且删除嵌套 `thread::scope`；`NONCE_SEED`/`NONCE_SEQ` 改为 `thread_local! Cell`；清理 `PackBatchBuilder`、`Compressor::encode_envelope/decode_envelope`、`struct AuthChallenge`、`RbsrRangeResp::leaf_entry_li`、`FetchMeta*`、`SeedOffer` 等死代码。

## 验收结果（已验证）

- `./sh/clippy.sh` 在全工作区（11 个成员包）启用 `disallowed_types = "deny"` 下零错误零警告通过。
- `./test.sh` 全量测试 `163/163` 通过（`0 skipped`）。
- 审查子代理对照 `./skill/rust.md` 审计 `git diff`，全部审计修复项已落地并复验通过。
