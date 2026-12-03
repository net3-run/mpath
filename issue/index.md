# mpath & msync 架构演进与高性能同步任务总览

本文档为 `mpath` 多路径传输协议栈与 `msync` 高速增量同步引擎的架构审查、瓶颈分析与演进路线总索引。

## 核心架构目标

1. **全面超越 `rsync`，逼近并超越 IBM Aspera FASP / 镭速（Raysync）WAN 吞吐**
   - 仅以 `rsync` 作为对标基准（已停止与原版 `compio` 对比）。
   - **严禁使用喷泉码**：采用「精准主动 Pacing + 延迟队列梯度感知 + 无损/丢包解耦速率控制 + 选择性 NACK」架构，以极低 CPU 开销跑满高延迟、高丢包及受 ISP 令牌桶限速的广域网链路。
2. **Thread-Per-Core 零共享原语与 `hio` 深度复用**
   - 全工作区同步 `hio/clippy.toml` 的 `disallowed-types` 静态封禁清单：禁止 `Arc`、`Weak`、`Mutex`、`RwLock`、全部 `Atomic*` 以及标准库 `HashMap`/`HashSet`/`RandomState`/`DefaultHasher`。
   - 统一使用 workspace `ihash 0.2.3`（`HashMap`/`HashSet`/`hash64`/`hash128`/`hash256`）及 `hio` 原语（`LocalBuf`/`PooledBuf`/`BufPool`、`hio::chan::spsc`、`hio::sync::Notify`、`hio::time`）。
3. **奥卡姆剃刀精简与模块化**
   - 清理零生产调用方的死代码与空壳抽象，将过度拆分的 23 个 crate 收敛为高内聚、低耦合的精简工作区（`mpath-codec`、`mpath-link`、`mpath-cc`、`mpath-core`、`mpath-ctl`、`mpath-nat`、`mpath-punch`、`mpath-hio`、`mpath-ssh`、`msync`、`mpath-sim`）。
4. **SOTA 内容分块、零拷贝流水线与高成功率 NAT 穿透**
   - 参考 **FastCDC (USENIX ATC '16)**、**UltraCDC (IPCCC '22)**、**SuperCDC (IEEE ICCD '22)**、**VectorCDC (USENIX FAST '25, VRAM/VAE 13–30 GB/s SIMD)** 与 `ihash 0.2.3` 优化分块与增量校验热路径。
   - 参考 `../easytier`（`EasyTier`）与 RFC 5128 重构多 STUN 分类、多网卡双栈候选、低 TTL 生日悖论/预测对称打洞与 TCP 同时打开，覆盖 `~/.config/action/host.js` 全部服务器两两打洞测试与 SSH 自动化前后置清理。

## 学术论文与工程参考矩阵

| 领域             | 参考论文 / 工程                                                                        | 核心机制                                                                                                                                                                                                            | 对应 Issue                                                                                                                                                                              |
| ---------------- | -------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 内容分块与摘要   | FastCDC (ATC '16), UltraCDC (IPCCC '22), SuperCDC (ICCD '22), **VectorCDC (FAST '25)** | hashless RAM/VRAM 极值搜索 SIMD（15x–207x）、单滑动窗零拷贝切分、以 `ihash::hash128/256`（20–40 GB/s）替代单块重复 BLAKE3                                                                                           | [`006`](./done/006_msync_sota_cdc_ihash_and_delta_protocol.md)                                                                                                                          |
| 高速 WAN 传输    | IBM Aspera FASP / Raysync、BBRv3、Copa (MIT)、PCC Vivace (NSDI '18)                    | Pacing 整形防突发、延迟梯度避拥塞（Bufferbloat）、随机丢包与拥塞退让解耦、选择性 SACK/NACK 精准补传、trTCM policer 自适应重探测                                                                                     | [`005`](./done/005_hio_subms_pacing_gro_and_tx_nonblocking.md), [`007`](./done/007_aspera_raysync_adaptive_cc_and_mp_scheduler.md)                                                      |
| 多路径与端口调度 | SIGCOMM '11 / '16、Altman et al. (INFOCOM '06)、ECF / BLEST / Peekaboo                 | UDP 默认 `4`（上限 `8`）与 TCP 默认 `3`（上限 `6`）解耦并发；公网 V4/V6 + 覆盖网/Tailscale/LAN 四通道并发抢先建联与动态热聚合；DPLPMTUD（IPv4 `1472`/IPv6 `1452`、`EMSGSIZE` 零 RTT 缩窄、DF 保护与混合流黑洞检测） | [`002`](./done/002_random_fixed_port_and_udp_tcp_concurrency.md), [`007`](./done/007_aspera_raysync_adaptive_cc_and_mp_scheduler.md), [`015`](./done/015_dplpmtud_and_hio_dont_frag.md) |
| NAT 穿透         | `../easytier` (`easytier-core/src/connectivity/`)、RFC 5128 / 6887                     | 多公网 STUN 无 `CHANGE-REQUEST` 判定、`EasySym` 步长+回绕预测、`HardSym` 84+ socket 预置置换喷射、UDP 双向确认、TCP STUN + `accept`/`connect` 协同、UPnP/NAT-PMP/PCP                                                | [`008`](./done/008_easytier_nat_punch_and_all_pairs_server_matrix.md)                                                                                                                   |

## 任务队列

### 已完成 (`done/`)

| 编号  | 标题                                                                                     | 状态             | 文档                                                                                  |
| ----- | ---------------------------------------------------------------------------------------- | ---------------- | ------------------------------------------------------------------------------------- |
| `001` | `compio`/`crossfire` 全量迁移至 `hio` 与零拷贝运行时                                     | Done (`3e1868a`) | [001](./done/001_hio_migration_and_zero_copy_runtime.md)                              |
| `002` | 操作系统随机固定端口池与 UDP/TCP 解耦并发                                                | Done (`12a7a93`) | [002](./done/002_random_fixed_port_and_udp_tcp_concurrency.md)                        |
| `003` | 全工作区 `clippy.toml` 零原子/零锁门禁与奥卡姆剃刀 Crate 合并                            | Done             | [003](./done/003_clippy_zero_atomic_and_occam_crate_consolidation.md)                 |
| `004` | `mpath-core`/`mpath-hio` 热路径 $O(1)$ 数据结构与零拷贝 `hio_buf` 重构                   | Done             | [004](./done/004_mpath_core_hotpath_o1_structures_and_zero_copy_hio.md)               |
| `005` | `hio` 亚毫秒 Pacing 与 `UDP_GRO` 分段元数据补齐（`005` 闭环）                            | Done             | [005](./done/005_hio_subms_pacing_gro_and_tx_nonblocking.md)                          |
| `006` | `msync` SOTA 分块/`ihash128` 引擎、`mtime`/RBSR 修复与单遍遍历                           | Done             | [006](./done/006_msync_sota_cdc_ihash_and_delta_protocol.md)                          |
| `007` | Aspera/Raysync 自适应拥塞控制（无喷泉码）、PMTUD 降档与 ECF/BLEST 调度                   | Done             | [007](./done/007_aspera_raysync_adaptive_cc_and_mp_scheduler.md)                      |
| `009` | 广域网高保真仿真对齐（`BinaryHeap`、trTCM/CoDel/PMTUD/有损 TCP）                         | Done             | [009](./done/009_wan_sim_calibration_and_cpu_alloc_profiling.md)                      |
| `011` | 双栈公网 IP 发现、多源 DoH、BT IPv6 DHT 冷启动与并发热加打洞                             | Done             | [011](./done/011_pubip_doh_dualstack_punch.md)                                        |
| `012` | 参考 `tquic`/`xquic`/`picoquic`/`noq`/`gm-quic` 的 MPQUIC 优化                           | Done             | [012](./done/012_mpquic_reference_optimizations.md)                                   |
| `013` | 深度 Profile、热路径反汇编打磨、VectorCDC 实测与竞品基准对比                             | Done             | [013](./done/013_profiling_disasm_and_vectorcdc.md)                                   |
| `014` | 修复 `mpath-hio` RX 50 ms 假死、NAT 重绑定劫持与单入口 7 路径膨胀                        | Done             | [014](./done/014_hio_rx_stall_multipath_rebind_and_loopback_perf.md)                  |
| `008` | 补齐 EasyTier 84/25 socket / TCP 打洞闭环与全服务器两两实测矩阵                          | Done             | [008](./done/008_easytier_nat_punch_and_all_pairs_server_matrix.md)                   |
| `010` | 广域网实机 `msync` vs `rsync` 多场景基准采集与每机 `work_root` 适配                      | Done             | [010](./done/010_wan_bench_vs_rsync_and_ssh_cleanup_hardening.md)                     |
| `015` | SOTA DPLPMTUD 状态机与 `hio` IPv6 DF / `dont_frag_ok` 联动优化                           | Done             | [015](./done/015_dplpmtud_and_hio_dont_frag.md)                                       |
| `019` | `mpath-obfs` 零加密 `ihash` 混淆层与 `mpath-core` 低延迟 Datagram/漫游                   | Done             | [019](./done/019_mpath_obfs_and_core_datagram.md)                                     |
| `020` | `bbb-term` Sans-I/O 终端状态机、SSP 状态同步与自适应输入预测                             | Done             | [020](./done/020_bbb_term_emulator_ssp_and_predict.md)                                |
| `021` | `mpath-boot` 通用打洞提取、`mpath-hio` `HioMpMux` 与 `mpath-ssh` 跨平台                  | Done             | [021](./done/021_mpath_boot_and_hio_mux.md)                                           |
| `022` | `bbb` 跨平台 PTY（Unix / Windows ConPTY）、本地 TTY 与守护 IPC                           | Done             | [022](./done/022_bbb_pty_tty_and_ipc.md)                                              |
| `023` | `bbb` 完整守护进程、客户端、SSH 启动、断网漫游与精确空闲退出                             | Done             | [023](./done/023_bbb_daemon_client_and_roaming.md)                                    |
| `016` | 修复 `Smooth` 拥塞模式失效、`Highspeed` Policer 解锁死代码与 GSO 合包                    | Done             | [016](./done/016_cc_smooth_policer_fix_and_gso_run.md)                                |
| `017` | 深度复用 `hio`、零拷贝热路径重构与死代码清理                                             | Done             | [017](./done/017_hio_reuse_zero_copy_hotpath_and_dead_code_cleanup.md)                |
| `018` | `~/.config/action` 多主机交叉编译调度与 `msync/bench` `bench.md` 改造                    | Done             | [018](./done/018_action_config_cross_compile_and_bench_md_pipeline.md)                |
| `024` | `~/.config/action` 全平台实机测试与 `skill/bench.md` 性能基准评测                        | Done             | [024](./done/024_cross_host_test_and_bbb_bench.md)                                    |
| `025` | 子代理代码规范审查重构与全仓库文档修订                                                   | Done             | [025](./done/025_code_review_and_docs.md)                                             |
| `026` | 热路径剖面优化、`bbb-term` 滚动渲染与并发 SSH/STUN 启动                                  | Done             | [026](./done/026_hotpath_profile_opt_and_concurrent_boot.md)                          |
| `027` | 核心传输栈与拥塞控制 SOTA 重构（时间轮 / 零拷贝混淆 / BBRv3 交付率 / L1d 瘦身）          | Done             | [027](./done/027_core_cc_sota_delivery_rate_zero_copy_obfs_and_mux_wheel.md)          |
| `028` | `msync` 数据面 AEAD、自适应块长 FastCDC、扁平路径索引与零拷贝流水线                      | Done             | [028](./done/028_msync_aead_adaptive_cdc_flat_path_and_zero_copy_pipeline.md)         |
| `029` | `bbb-term` COW 行共享、$O(R)$ 滚屏区间渲染、SSP 乐观流水线与 `hio` 异步 PTY              | Done             | [029](./done/029_bbb_cow_grid_o_r_scroll_ssp_and_hio_async_pty.md)                    |
| `030` | 控制面安全加固、`hio` 深度复用与跨 Crate 死代码清理                                      | Done             | [030](./done/030_control_plane_hardening_hio_reuse_and_dead_code_pruning.md)          |
| `031` | `mpath-obfs` 单遍 AEAD/AEGIS、2048-bit 防重放与 `mpath-codec`/`mpath-link` 零拷贝 VarInt | Done             | [031](./done/031_obfs_sota_aead_aegis_replay_and_codec_varint.md)                     |
| `032` | `mpath-core`/`mpath-cc`/`mpath-sim` 零拷贝 ACK、无死锁 FEC、ECN、真 BBRv3 与多流公平性   | Done             | [032](./done/032_core_cc_zero_copy_ack_fec_ecn_bbrv3_and_sim_fairness.md)             |
| `037` | `mpath-boot` Happy Eyeballs、NAT/PCP 穿透闭环、依赖去重与 Post-030 遗留收敛              | Done             | [037](./done/037_boot_nat_punch_sota_happy_eyeballs_pcp_and_post030_consolidation.md) |

### 待办 (`todo/`)

| 编号  | 标题                                                                              | 状态                                                                          | 文档                                                                                |
| ----- | --------------------------------------------------------------------------------- | ----------------------------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| `033` | `mpath-hio`/`hio` 零拷贝池化切片、时间轮、内核卸载与 `SO_REUSEPORT` cBPF 多核导流 | 阻塞（外部 `io/hio` 并行修改中，`mpath-hio` 侧已完成）                        | [033](./todo/033_hio_runtime_zero_copy_wheel_kernel_offload_and_mux_cbpf.md)        |
| `034` | `msync` 安全闭环、扁平静态索引、单遍并行 FastCDC 与真零拷贝 `io_uring` 流水线     | 进行中（安全/索引/单遍 CDC/WAL 完成；全 fd I/O 与 `SEEK_HOLE` 留待后续）      | [034](./todo/034_msync_sota_security_flat_catalog_single_pass_cdc_and_io_uring.md)  |
| `035` | `bbb-term` 8B `Cell`、2+ GiB/s SIMD 解析器、字素簇保真与 SOTA SSP                 | 进行中（§1/§2/§4 完成；83 B 行滚动未达 2 GiB/s）                              | [035](./todo/035_bbb_term_8b_cell_2gibs_simd_parser_grapheme_and_sota_ssp.md)       |
| `036` | `bbb` UDS 鉴权防提权、`pidfd` 无 TOCTOU、亚 500ms 无限漫游与全异步 Reattach       | 进行中（安全/漫游/Reattach/Mock 去重完成；剩 Windows ConPTY 全异步）          | [036](./todo/036_bbb_security_sub500ms_roaming_async_io_win_conpty_and_reattach.md) |
| `038` | 全工作区 SOTA 基准矩阵、汇编剖析流水线与跨机实测文档收官                          | 进行中（全工作区门禁与 5 机非 `hio` 测试完成；`c1` `hio_uring` 等外部 `hio`） | [038](./todo/038_sota_bench_suite_profiling_pipeline_and_workspace_polish.md)       |
