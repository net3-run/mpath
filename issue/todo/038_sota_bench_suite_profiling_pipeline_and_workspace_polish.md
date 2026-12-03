# Issue 038: 全工作区 SOTA 基准测试矩阵、汇编剖析流水线与跨机实测文档收官

状态：进行中（cc 基准与剖析门禁已完成）
优先级：P1
依赖：`031`、`032`、`033`、`034`、`035`、`036`、`037`
正交修改范围：各 crate `benches/`、`action.js`、`sh/profile.sh`、全局测试门禁与 `i18n/zh/` 文档修订

## 对标与工程规范

- 内部规范：`./skill/loop.md`（评测、Profile/汇编分析、复盘）、`./skill/bench.md`（统一 Harness、`parity` 指纹、SVG/Markdown 拆分）、`./skill/test.md`（`~/.config/action/` 多主机正交测试）、`./skill/doc.md`（文档写法与 `i18n-site`/`mdt` 发布审批门禁）。
- 本机已安装剖析工具：`cargo-asm`、`/usr/bin/llvm-objdump`、`/usr/bin/objdump`、`hyperfine`（按需辅以 `perf` / `flamegraph` / `samply`）。

## 基准盲区与工程收官清单

### 1. `[P1]` 补全五大子系统关键 Microbench 与真实负载对比 Harness

1. **`mpath-cc/benches/cc_hotpath.rs`（当前空白）**：补齐 `Highspeed` (BBRv3)、`Smooth` (LEDBAT++/Copa)、`Balanced` (RFC 9438 CUBIC)、`DeliveryRateEstimator` 与 `MinMax` 的单次 `on_ack`/`on_loss`/`decision`/`on_sent_at` 纳秒微基准（验 `< 4 ns` 目标）。
2. **`mpath-hio/benches/hio_hotpath.rs`（当前空白）**：补齐 `HioMpMux` `M ∈ {1, 64, 1024, 10000}` 定时与收发延迟、UDP `GSO/GRO/sendmmsg/recvmmsg`、零拷贝 `SharedPooledBytes` vs 旧拷贝路径、`TcpLink` (`AsyncReadManaged` + `write_zc`) 单流 GiB/s 吞吐与 8 核 `SO_REUSEPORT` cBPF 扩展比基准。
3. **`mpath-core` & `mpath-obfs` 基准增补**：
   - `mpath-core/benches/core_hotpath.rs` 增加 GF(256) GFNI vs Split-Nibble 编码/双包丢失解码吞吐（GiB/s），以及无拷贝 `TxSink` 对比；
   - `mpath-obfs/benches/obfs_hotpath.rs` 增加 `ObfsLink` 原地 `seal`/`open`、2048-bit `ReplayWindow`、`Aegis128L` vs `aws-lc-rs`/`ring` AES-128/256-GCM 对比。
4. **`msync/benches/sync_hotpath.rs`（当前仅覆盖 256 KiB 小样例）**：补齐 **64 MiB 单遍并行 CDC+哈希吞吐**、**10 万/100 万文件 `SyncCatalog` 插入/RBSR 摘要/拆分内存与延迟**、`autozstd` 混合语料（可压/不可压切换）+ `PackBatch` 字典压缩比、以及单机环回端到端同步流水线基准。
5. **`bbb-term` & `bbb` 真实负载与竞品对标**：
   - 修正 `bbb-term/benches/term_hotpath.rs` 与 `bbb/bench/main.rs` 测生产实跑的 `encode_diff_into` + `decode_apply_diff`，新增 **4000 行 COW 滚屏洪峰解析与 Diff 基准**、`pure_ascii_200x60` 与 SSP 分片重组基准；
   - `bbb/bench/main.rs` 新增 **高吞吐 PTY 流（`cat`/`yes` 背压与合帧延迟）**、**真实 WAN 丢包漫游切换毫秒延迟**、以及与 **`mosh`/`ssh`** 的端到端延时及带宽横向对比（输出结果迁移至 `sonic-rs`）。

### 2. `[P1]` 标准化 `action.js` 调度与汇编/热点剖析脚本（`sh/profile.sh`）

- 为 `mpath-core`、`mpath-cc`、`mpath-obfs`、`mpath-hio`、`msync`、`bbb-term` 补齐或校验 `action.js`（对齐根 `action.js` 与 `bbb/action.js`），使 `rs.bench` 与 `parity` 一致性指纹校验全工作区可用。
- 新增可重复执行的汇编与热点剖析脚本 `sh/profile.sh`（基于 `cargo-asm` / `llvm-objdump` / `hyperfine`），自动化断言与检验：
  1. `mpath-cc`（`CoreState`/`Balanced`/`Highspeed`）与 `mpath-core::tx_sched` 热路径汇编中 **0 次 `__udivti3` / `__divti3`** 软件 128 位除法；
  2. `mpath-obfs` 与 `mpath-core::fec` 发射期望的 AES-NI/VAES/VPCLMULQDQ/GFNI 或 SIMD 指令序列；
  3. `hyperfine` 对比 `msync` vs `rsync` 本地/回环大目录及大文件冷热同步耗时与 RSS 峰值。

### 3. `[P1]` 多平台真实主机实测与全仓库门禁收官

- 依据 `./skill/test.md` 与 `./skill/bench.md`，使用 `~/.config/action/` 真实主机矩阵执行：
  1. `rs.test` 多平台全量测试（x86_64 Linux、ARM64、macOS、Windows）；
  2. `msync/bench/bench.js` 5 场景广域网实机对比 `rsync` 与 `bbb/bench/bench.js` 多机采集（更新 `bench/data/*.json` 与 `i18n/zh/bench/*.md` SVG 图表）；
  3. 全工作区门禁复查：`TMPDIR=/var/tmp cargo check --workspace --examples`、`./sh/clippy.sh`（0 警告）、`./test.sh`（0 失败/0 无故跳过）、`cargo shear`（0 问题）、`cargo tree -d -e normal --workspace`（0 双版本加密或重型冗余依赖）、全仓 `src/` **0 内联 `#[cfg(test)]`** 与 `skill/rust.md` 规范核验。
  4. 按 `./skill/doc.md` 同步修订各变动 crate 的 `i18n/zh/README.md` 与 `examples/`（保持代码、文档、示例逻辑完全一致），提交用户审阅后再按审批执行 `i18n-site` 与 `bun x mdt`。

## 验收标准

- 五大子系统全部拥有可一键复现、输出 `parity` 指纹与定量延迟/吞吐/内存指标的 benchmark；`sh/profile.sh` 校验热路径零 128 位软除法；多机 `rs.test` 与 `rs.bench` 全通过并产出更新后的中文文档与评测报表。

## 本轮进展（2026-11-28）

- 新增 `mpath-cc/benches/cc_hotpath.rs`：三种算法的 `on_ack` + `decision` + `on_sent_at` 稳态微基准。
- `sh/profile.sh` 汇编门禁：按所属 crate 统计 `__udivti3`/`__divti3`，当前 `mpath-cc`、`mpath-core`、`mpath-obfs`、`bbb-term` 全部为零；同时校验 obfs 的 AES/PMULL 与 FEC 的 `pshufb`/`tbl`。
- `sh/profile.sh bench` 用 `msync serve --insecure-dev-secret` 环回与 `rsync` 对同一 133 MiB 混合负载（含 200 个小文件）各跑三轮，校验内容指纹并输出中位耗时、吞吐与峰值 RSS。本机两次采样分别：rsync 172.5 / msync 337.3 MiB·s⁻¹；rsync 447.1 / msync 362.7 MiB·s⁻¹，msync 峰值 RSS 74 MiB、rsync 9.3 MiB。小文件与 AEAD 开销下 msync 不占优，需继续优化。
- `msync` 基准补齐 64 MiB 单遍 FastCDC+BLAKE3（约 966 MiB/s）与 10 万条扁平索引插入（21.1 ms，4.7 M 条/s）。
- 全工作区 `cargo clippy --all-targets --all-features -D warnings` 0 警告；`./test.sh` 323 通过、2 跳过。
- `mpath-cc`、`mpath-core`、`mpath-obfs`、`bbb-term`、`msync` 增加 `action.js` 基准路由。
- 剩余：`mpath-hio` 基准（依赖 033）、`msync`/`bbb` 大负载基准、多主机 `rs.bench` 与图表文档。

### 2026-11-28 环回大负载与 `rsync` 对比

- `msync` 拉取大文件先取认证分块摘要，按块校验后跳过整文件 BLAKE3 重读（`root_trusted`）；有本地基线时始终签名优先以支持分块复用，无基线时仅低 RTT 启用签名优先。1.15 GiB 混合负载首跑由约 3.55 s 降至 1.23 s。
- 环回在 `pin_cpu` 下启用 8972 B 路径 MTU；1.15 GiB 大文件单次由关闭时的 2.85 s 降至 1.23 s，小文件收益有限，非回环与非绑核路径保持探测 MTU。
- 新增 `msync/bench/rsync_bench.py`：合成 1.15 GiB、5000 小文件，以及真实 3009 文件源码仓库与 8227 文件 crate 源；交替运行、SHA-256 全量校验、中位耗时与峰值 RSS，支持 `--corpus label=path` 与 JSON 输出。服务端日志落盘避免管道写满阻塞；基准默认 `RUST_LOG=warn`。
- `rsync` 增量补 `--modify-window=-1`：默认 1 秒 mtime 粒度会漏判同秒内的 4 KiB 改写，导致对照结果不可信。
- 最终回环中位：1.15 GiB 全量 `msync` 1227 ms 对 `rsync` 1645 ms（1.34x）；5000 小文件 788 对 808 ms（1.03x）；源码仓库全量 632 对 683 ms（1.08x），4 KiB 增量 78 对 129 ms（1.65x）；crate 源全量 2682 对 2383 ms（0.89x），4 KiB 增量 72 对 199 ms（2.76x）；单文件 1 MiB 增量 1131 对 927 ms（0.82x，回环下本地重建成本占主导）。
- 已知差距：1.15 GiB 全量时 `msync` 峰值 RSS 约 568 MiB，`rsync` 约 9.2 MiB，主要来自 `hio` 接收页池与 `mpath` 在途窗口，后续按 MTU 与在途字节收紧。

### 2026-11-28 有向链路矩阵、netns 仿真与参数回收

- 新增 `msync/bench/run_matrix.js`：部署一次后跑全部可达有向链路，失败链路记入 `failed_li` 但不中断其余链路；新增 `msync/bench/netns_sim.sh`：单机双 network namespace + `tc netem` 复现高 RTT/丢包链路，msync 与 rsync daemon 同向 `push` 对比。
- 修复基准可信度问题：`serve`/`push`/`pull` 统一补 `--insecure-dev-secret`；rsync daemon 启动重试 3 次；高 RTT 主机 SSH 哈希/目录探测超时放宽；`bench.js` 支持 `MSYNC_BENCH_NO_AUX=1` 并在慢检查前落盘部分结果；rsync daemon 以 `uid/gid = root` 运行且改为同向 push（旧脚本实际在空目录上自拷，对照无效）。
- 11 条有向链路、48 个有效场景：逐链路几何平均 1.16–3.88x，9 条链路 ≥2x；n1→sea 的 rsync 三个场景全部 30 s 超时，msync 13–15 s 完成。完整表格与瓶颈分析见 `msync/i18n/zh/bench/pairwise.md`。
- 仿真（10 MSS 基线，100 ms RTT、16 MiB 单文件、4 端口）：0% 丢包 msync 1.55 s / rsync 2.31 s（1.49x）；1% 丢包 1.64 s / 2.78 s（1.70x）；1% 丢包下 `highspeed`/`balanced`/`smooth` 为 80/4.9/3.65 Mbps；5% 丢包 1/2/4 端口为 4.26/2.14/1.82 s（30/59/70 Mbps），单端口已慢于 rsync 3.64 s；1% 丢包 8 端口 1.62 s，较 4 端口无增益。
- `PmtudState` 新增小包确认：连续 3 个大包丢失且无近期小包 ACK 时，路径主动发一个小于 MTU 的 Ping；收到 Pong 后标记“小包可达”，黑洞快速回退不再依赖应用层小包流量。`mixed_traffic_blackhole` 在 32 MSS 下由约 3 s 恢复到 0.26 s，`general_loss` 仍不误判。
- `msync` 同步会话的初始窗口取 16 MSS，`mpath-core` 库默认仍为 IW10：0/1/5% 丢包分别 1.46/1.53/1.68 s，较 10 MSS 的 1.55/1.64/1.82 s 快 6%/7%/8%，且四路径均匀使用。20 MSS 在 0% 更快（1.41 s）但 5% 退化到 1.97 s；24 MSS 以上会使 128 KiB 传输挤在一条路径，故不采用。
- 真实公网 A/B（同一 15.13 MiB 文件，新旧客户端交替 5 轮，取 `elapsed_ms` 中位）：c1→sea 3783 → 3550 ms（配对几何 1.08x，4/5 胜），c2→n1 1142 → 1091 ms（1.035x，4/5 胜）；实测丢包 9–27% / 5–12%，16 MSS 仍为 4/5 轮更快。
- FEC 1/2 奇偶包在 1% 丢包下把线上字节放大 1.8/3.0 倍，完成时间 3.50/2.50 s，无稳定收益；不纳入 `--fec-parity` 参数，避免误用。
- 门禁：`cargo +nightly fmt --check`、`cargo clippy -p msync -p mpath-cc -p mpath-core --all-targets -- -D warnings`、`./test.sh` 全通过。

### 2026-11-28 拉取方向实测与长稳修复

- 新增 n1→c1 拉取方向 A/B（`msync pull` 对 `rsync --daemon`，各 3 轮取中位）：132 MiB 全量 4846 对 14611 ms（3.02x）；1000 个 4 KiB 小文件 953 对 9381 ms（9.84x）；已有副本上远端改 1 MiB 1078 对 9860 ms（9.15x），线上仅 1.86 MB、复用 132.4 MB。完整口径见 `msync/i18n/zh/bench/pairwise.md`。
- `mpath-core` 修复重传 `HelloAck` 使用新 wire seq 造成的控制帧空洞：握手完成时用 `RecvBitmap::skip_through` 丢弃握手期空洞，首个 DATA 不再卡在 `una` 之后；新增 `retransmitted_hello_ack_with_fresh_seq_does_not_wedge_una` 回归测试。
- `mpath-cc` 的 Highspeed 毫秒时基由 `u32` 改为 `u64`，去掉 49.7 天封顶；相关 `_MS` 常量同步改宽，`lt_verify_stamp_us` 改由毫秒饱和乘 1000，避免同字段混用两种时基。
- `msync` 读取本地 ChunkCache/BaselineMap 失败时不再 `unwrap_or_default` 静默清空，改为 `log::warn!` 后重建，损坏状态可在日志中定位。

### 2026-11-28 第三轮 per-crate 审查与高优先级修复

- `mpath-core`：FEC parity 不再分配/消耗 wire seq（否则每个 parity 在对端 `una` 上永久凿洞）；`AckFrame` 新增精确 `encoded_len` 与 `trim_sack_to_fit`，发送前按路径 MTU 裁剪 SACK，250 区间的 ACK 不再因超长而完全发不出；关闭后清空 ACK 紧急标记与待发控制帧，`next_timer` 在 `Closed && !close_pending` 返回 `None`，消除自旋。
- `mpath-cc`：Fixed 的绝对速率哨兵不再作为 ppm 增益泄漏到 Highspeed/Smooth/Balanced；切回 Fixed 时恢复 `cfg.pacing_gain_ppm` 绝对速率并重启 pacing；`CongestionConfig::decode` 与 `CoreState::new` 统一做窗口/目标延迟消毒；新增 Fixed→Highspeed 哨兵回归测试。
- `mpath-hio`：致命链路新增 `dead_link_li`，`mark_link_paths_lost` 同时清 `path_map`、停用 `bind_li` 并丢弃队列页，`route`/`register_path`/`expand` 拒绝死链路；TCP RX/TX 补齐 `ConnectionReset`/`ConnectionAborted`/`NotConnected` 等致命分类。
- `msync`：`tx_buf_max` 提升到 16 MiB，覆盖单个 8 MiB 硬上限块，修复大块永久 `WindowFull` 死锁；`ChunkSig` 携带 `root_digest` 并与 manifest root 比对，使全量下载跳过整文件重哈希的前提真正成立；`async_prepare_part_with_reuse` 与 `finalize_part` 早期失败会删除 staging，避免 `.msync.part.*` 泄漏。
- 审查结论：core 12 项、cc 5 项、hio 8 项、msync 7 项；本轮修掉两处严重（FEC 空洞、SACK 超 MTU）与一处 msync 死锁；`hio close 无界` 已在 `b07ce75` 修复（shard close 入队 2 s + ack 8 s，`shard.rs:68-69/190-195`）。剩余项（AckFrame 拷贝、块元数据计费、catalog O(N²)、TCP attach 竞态）留待下一轮。

## 跨平台 QA 与基准快照（2026-11-28，loop rounds 1-5 收尾）

- **macOS（本机）**：`cargo +nightly fmt --check`、`clippy --workspace --all-targets --all-features -D warnings`、`nextest --workspace --no-fail-fast`（472/472）、`cargo shear` 全绿；`#[allow(...)]` 已清零（`mpath-cc` 的 `large_enum_variant` 在状态瘦身后不再触发，直接删除）。
- **Linux x86_64（pj）**：`nextest --workspace --no-fail-fast` 472/472（2 skipped，`main = 7e983bc`）。两处 Linux 专有的 `EADDRINUSE` 均已修复：`mpath-hio` 的 close 后重绑在 listener 层做 5 ms × 40 有界异步重试（`e9773ed`）；`msync serve` 固定端口跨会话重绑在 runner 层做同预算重试（`15af84c`）。`hio_ephemeral_pool_single_entry_expansion_and_rebind_fixed` 与 `serve_random_fixed_ports_persist_across_sessions` 在 pj 上连续通过。
- **基准快照（`--quick`，同机同轮）**：
  - `core_hotpath/tx_rx_loopback_1k_pkts` 1.053 ms（946 Kelem/s，较上一基线 −17.5%）；`tx_rx_4path_5pct_loss_sack` 423 µs；`reassemble_1mib_block_ooo` 6.2 GiB/s。
  - `cc_hotpath`：highspeed 87.8 ns、smooth 56.6 ns、balanced 35.7 ns（`AlgoState` 保持内联，未装箱）。
  - `term_hotpath`：纯 ASCII 连续流 2.56 GiB/s、pure_ascii_200x60 100.6 µs、pure_cjk 402.6 µs、mixed_ansi_utf8 483.7 µs（584 MiB/s）、`ssp_dict` 40 帧 3434 → 2901 B（−15.5%）。
  - `msync sync_hotpath` 与 `obfs_hotpath` 本轮未取到稳定数值（共享机器负载），不纳入结论。
- **已知遗留（非阻塞）**：`put_utf8_run` 宽字符每字符仍重复取行；混合解析未达 2 GiB/s；FEC >10% 丢包时超出 25% 上限部分依赖重传；`SyncCatalog` warm start 尚无订阅会话消费者；macOS 掉电屏障已用 `F_FULLFSYNC`，但仅覆盖状态层文件。

### 2026-11-29 r7 基准与门禁收官

- `mpath-hio` 新增 `action.js` 与扩充 `hio_hotpath`（详见 033 轮次记录）：定时轮 1/64/1024/10000 四档，补齐 UDP 批处理、GRO 共享切片、slab 零拷贝与 TCP 回环；macOS 无 GSO 时显式跳过。
- `term_hotpath` 补齐 4000 行 COW 滚屏、`encode_diff_into`、差分往返与 SSP 分片倒序重组基准；宽字符快速路径见 035。
- 门禁（macOS 本机，`env -u CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER`）：`cargo fmt -p ... --check` 干净；`clippy -p mpath-core -p mpath-cc -p mpath-hio -p mpath-sim -p bbb-term --tests --all-targets --all-features -- -D warnings -W clippy::absolute_paths` 0 警告；`nextest -p ... --no-fail-fast` **274/274**；`cargo shear -p ...` 无问题；`./sh/profile.sh asm` 四基准零软 128 位除法，`./sh/profile.sh simd` obfs 2853 / core 24 条向量指令。
- 基准快照（`--quick`）：core ack 103.0 ns、data 66.7 ns、loopback 1.078 ms、4 路径 494 µs、重组 6.06 GiB/s；cc highspeed 83.2 / smooth 52.0 / balanced 36.8 ns；hio 定时轮 10k 114.5 µs（87.3 Melem/s）、TCP 往返 12.2 µs；term 见 035。

### 2026-11-29 r7+ 收官验证与跨机门禁（commit `44bf8d0` + 文档更新）

- **环回打洞稳定性根因修复**：`mpath-boot/src/tcp/mod.rs` 的 `prepare_tcp_punch` 在 `peer_ip.is_loopback()` 时跳过 1.2 s 公网 STUN 反射，并在环回虚拟地址 bind 失败时回退到 `127.0.0.1:0` / `::1:0`，将 `msync::e2e_sync local::bootstrap_tcp_punch_fallback_when_direct_tcp_is_unreachable` 从 13.16 s（偶发 8.07 s 超时）压降至 0.4 s 内，连续 3 轮压测 3/3 通过。
- **全工作区编译与依赖门禁**：
  - `cargo fmt --check` 通过；
  - `cargo clippy --workspace --tests --all-targets --all-features -- -D warnings -W clippy::absolute_paths`：0 警告；
  - `cargo clippy -p mpath-pubip -p msync --no-default-features --lib -- -D warnings -W clippy::absolute_paths`：0 警告；
  - `cargo clippy --workspace --examples -- -D warnings -W clippy::absolute_paths`：0 警告；
  - `cargo clippy -p mpath-ctl -p mpath-ssh -p bbb --lib --target x86_64-pc-windows-gnu -- -D warnings -W clippy::absolute_paths`：0 警告（含修复 `mpath-hio/src/udp.rs` Windows `needless_bool`）；
  - `cargo shear`：`no issues found`；`cargo tree -d -e normal --workspace`：RustCrypto 族零重复版本；
  - `src/` 下超过 600 行文件：0 个；`#[allow` / `#[expect` / 内联 `#[cfg(test)]`：0 处。
- **本机全量测试与剖析**：
- `./test.sh`（`env -u CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER`）：508 passed, 2 skipped；
  - `./sh/profile.sh asm` & `simd`：四套热路径基准 **0 处 `__udivti3`/`__divti3`**，`mpath-obfs` 命中 2853 条暗号向量指令、`mpath-core` 命中 24 条 shuffle 向量指令；
  - `./sh/profile.sh bench`（133.2 MiB 混合环回三轮中位）：`rsync 301.1 ms (442.5 MiB/s, 9.6 MiB RSS)` 对 `msync 488.8 ms (272.6 MiB/s, 77.3 MiB RSS)`（回环受小文件与 AEAD 影响，RSS 与单核环回尚有优化空间，真广域网多链路优势见 `msync/i18n/zh/bench/pairwise.md`）。
- **跨平台测试与实机部署**：
  - `./node_modules/.bin/rs.test` 对工作区全部 10 个非 `hio` crate（`mpath-cc` / `codec` / `core` / `ctl` / `link` / `nat` / `obfs` / `punch` / `sim` / `bbb-term`）在 **`local` (macos)、`c1` (nixos)、`n1` (ubuntu)、`sea` (ubuntu)、`winyx` (windows)** 5 台实机全量通过；
  - `bbb` release 二进制已编译并部署至本机与 `c1`（旧守护进程已清理重启），`bbb c1 -- echo bbb_live_ok` 实测通过；
  - `c1` 全 17-crate Linux `nextest` / GSO bench 受外部 `/Users/z/rs/io/hio`（并发会话于 `hio_uring/src/uring/ring.rs:21` 引入未提交编译错误 `use libc::{c_int::MAX, off_t};`）阻塞，需待外部 `io/hio` 收敛后重跑 `c1` 的 `hio_uring` 与跨 9 机全量 `rs.bench` 图表刷新。
