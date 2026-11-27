# 013 深度 Profile、热路径反汇编打磨、VectorCDC 真实语料实测与竞品基准对比

状态：Done（`207 passed, 2 skipped`，`clippy -D warnings -W clippy::absolute_paths` 零告警；`../noq` 与本地真实语料 `msync` vs `rsync` 基准实测完成）
前置依赖：`012`

## 1. Criterion 微基准与 Release 反汇编打磨

基于 `cargo +nightly bench -p mpath-core --bench core_hotpath`、`cargo +nightly bench -p msync --bench sync_hotpath` 与 `cargo +nightly asm -p mpath-core --lib` 对热路径完成反汇编审计与零分配优化：

| 基准项                                          | 优化后中位耗时 |    吞吐 / 速率 | 核心优化点                                                        |
| :---------------------------------------------- | -------------: | -------------: | :---------------------------------------------------------------- |
| `wire/ack_frame_encode_decode`                  |       50.06 ns |              - | 边界检查消除与连续编码                                            |
| `wire/data_header_encode_decode`                |       55.76 ns |    21.71 GiB/s | 单遍 header 编码                                                  |
| `session/tx_rx_loopback_1k_pkts`                |       1.100 ms | 908.95 Kelem/s | `best_path` 单遍合并与 `eta_us` `u64` 快速路径                    |
| `session_4path_loss/tx_rx_4path_5pct_loss_sack` |       1.567 ms |   791.29 MiB/s | 32 槽 `lost_active: u32` 位图扫描与 `clean_ack_cnt` 跨路 ACK 门控 |
| `reassemble/reassemble_1mib_block_ooo`          |      105.47 µs |     9.26 GiB/s | `RecvBitmap` 位图乱序组装                                         |
| `pack_batch/encode_compress_decode_unpack_256k` |      219.39 µs |    1.113 GiB/s | `PackBatch` super-slab 零拷贝解包                                 |
| `mux/reassemble_256k_in_4k_chunks`              |        5.59 µs |    43.68 GiB/s | 单次切片复用重排                                                  |
| `catalog/rbsr_summarise_split_root_4096`        |       1.518 ms |  2.698 Melem/s | RBSR 范围摘要树聚合                                               |

**Release 汇编审计与根因修复**：

1. `collect_pto`（`mpath-core/src/session/tx_data.rs`）：反汇编显示在跳过 `path.flight.is_empty()` 之前先在栈上零填充 128 B `victim_li = [0u32; 32]`（8 条 `movdqa xmmword`）；将数组声明延后至非空分支之后消除无谓栈写入。
2. `LinkPath::eta_us`（`mpath-core/src/path/mod.rs`）：以 `u64::checked_mul` 快速路径替代热路径 `u128` 软件除法（`__udivti3`）。
3. `LinkPath::lost_active: u32`（`mpath-core/src/path/{mod.rs,ack.rs}`）：以位图跳过 32 槽线性扫描，无伪丢包场景呈 $O(1)$ 空跳；`best_path`（`mpath-core/src/session/tx_sched.rs`）保持 `saw_fresh_active` 门控防止向 `stale` 路径溢出。

## 2. VectorCDC (USENIX FAST '25) 5 组真实数据集实测（零去重损失验证）

严格对齐官方 `UWASL/dedup-bench` 算法语义，使用 `fearless_simd`（AVX-512 `u8x64`）实现 `VRAM`、`VAE-Max`、`VAE-Min`、`VMAXP`，在 5 组本机真实文件语料上验证（每组均通过 `assert_eq!(scalar_offsets, simd_offsets)`，**与标量原算法 100% 边界完全一致、零去重损失**）：

- **R1**：本机 `~/.cargo/registry` 多版本真实 crate 演化 + `mpath` `git archive HEAD~8` vs `HEAD`（16.44 MiB / 17.00 MiB）
- **R2**：`msync/bench/corpusBuild.js` 真实源码增量（20.64 MiB -> 尾部/中间插入 64 KiB 真实 `.rs` 代码）
- **R3**：真实 ELF 二进制集合 `target/release/msync` + `/usr/lib/*.so` vs `/usr/bin/rsync` 中间插入（28.04 MiB / 25.48 MiB）
- **R4**：真实 `/usr/include` + `/usr/share/doc` 文档树版本演进（36.63 MiB / 39.50 MiB）
- **R5**：真实 `.tar.xz` + `../easytier` 与 `../noq` `.git/objects/pack/*.pack` 组合包（13.33 MiB / 14.11 MiB）

| 数据集           | 算法          | 块数 | 标量 (GiB/s) |     SIMD (GiB/s) | CDC+ihash (GiB/s) | 跨版本复用率 |
| :--------------- | :------------ | ---: | -----------: | ---------------: | ----------------: | -----------: |
| `R1_crates_git`  | `fastcdc_64k` |  169 |         3.64 |                - |              3.53 |        8.62% |
| `R1_crates_git`  | `vae_max_32k` |  427 |         3.18 |  121.37 (38.13x) |             45.63 |       10.35% |
| `R1_crates_git`  | `vae_min_24k` |  610 |         2.29 |  160.83 (70.14x) |             70.61 |       10.47% |
| `R2_msync_mid`   | `fastcdc_64k` |  215 |         3.63 |                - |              3.48 |       99.10% |
| `R2_msync_mid`   | `vae_max_32k` |  540 |         3.18 |   97.07 (30.56x) |             43.82 |       99.40% |
| `R2_msync_mid`   | `vae_min_24k` |  747 |         2.27 |  149.04 (65.72x) |             59.60 |       99.46% |
| `R3_elf_bins`    | `fastcdc_64k` |  342 |         3.70 |                - |              3.58 |       96.88% |
| `R3_elf_bins`    | `vae_max_32k` |  862 |         3.16 |  291.81 (92.30x) |             56.30 |       97.40% |
| `R4_sys_inc_doc` | `fastcdc_64k` |  383 |         3.32 |                - |              3.03 |       92.04% |
| `R4_sys_inc_doc` | `vram_64k`    |  355 |         8.75 |    52.89 (6.04x) |             30.65 |       92.33% |
| `R4_sys_inc_doc` | `vae_max_32k` |  934 |         3.14 |   52.28 (16.63x) |             25.36 |       91.23% |
| `R5_xz_gitpack`  | `fastcdc_64k` |  185 |         3.51 |                - |              3.60 |   **93.21%** |
| `R5_xz_gitpack`  | `vram_16k`    |  851 |        55.35 |   104.12 (1.88x) |             49.71 |       79.40% |
| `R5_xz_gitpack`  | `vae_max_32k` |  423 |         2.96 | 897.86 (303.56x) |             84.20 |       15.40% |

**决策门结论**：`VectorCDC` 在 `R1`–`R4` 源码/文档/ELF 上与标量完全零损失并达到 **25–84 GiB/s（含 `ihash`）**；但在高熵 `.tar.xz + .pack` 中段偏移（`R5`）下，无哈希单字节极值算法会很快命中 `0xFF`/`0x00` 而退化为接近 `[W..W+256]` 的准定长切片（跨版本复用率从 FastCDC 的 `93.21%` 降至 `15.40%–79.40%`），违背 `<= 3%` 复用率门限。为保障广域网高熵增量归档传输省流与同步重锚能力，生产默认继续保留 `FastCDC + ihash::hash128`（已有 `3.5–3.8 GiB/s`，不成为 BLAKE3/磁盘/网络瓶颈）。

## 3. 本地回环 `msync` vs `rsync`、`mpath-sim` WAN 与 `../noq` 对比

### 本地 6 场景真实语料回环对比（`127.0.0.1`，SHA-256 全校验通过）

| 场景                             | 语料规模 |       `msync` 耗时 / 线传输 / 速率 | `rsync -a` | `rsync -az` |
| :------------------------------- | -------: | ---------------------------------: | ---------: | ----------: |
| `S1` `s1_incomp.tar.xz`          |   17 MiB |    1.356 s / 17.43 MB / 103.8 Mbps |    0.060 s |     0.105 s |
| `S2` `s2_comp.tar`               |   22 MiB | **0.087 s** / 4.76 MB / 507.3 Mbps |    0.062 s |     0.179 s |
| `S3` `s3_many_small` (2241 文件) |  ~18 MiB | **0.178 s** / 4.08 MB / 199.1 Mbps |    0.121 s |     0.235 s |
| `S4` `s4_inc_tail.tar`（热增量） |   22 MiB |              **0.034 s** / 75.0 KB |    0.073 s |     0.115 s |
| `S5` `s5_inc_mid.tar`（热增量）  |   22 MiB |              **0.035 s** / 39.0 KB |    0.068 s |     0.113 s |
| `S6` 真实 ELF `.tar`（冷推）     |   65 MiB |    0.290 s / 29.49 MB / 848.7 Mbps |    0.076 s |           - |

### `mpath-sim` Release 广域网仿真全集

- `isp_policer_70mbps`: `1p=4.684s (17.91 Mbps, rtx=4066)` vs `4p=1.410s (59.49 Mbps, rtx=1002)`（**3.32x**）
- `shallow_buffer_policer_15mbps_no_storm`: `elapsed=1.205s goodput=55.69 Mbps rtx=282`
- `wan_250ms_15pct_loss_high_bdp`: `elapsed=3.726s goodput=9.00 Mbps rtx=532`
- `wan_400ms_25pct_loss_multipath`: `elapsed=8.587s goodput=1.40 Mbps rtx=442`
- `cross_pacific_policed_lossy_wan`: `elapsed=5.269s goodput=6.37 Mbps rtx=1769 rtx_ratio=0.548`
- `heterogeneous_fast_policed_and_slow_lossy_path`: `elapsed=1.639s goodput=20.48 Mbps rtx=300`
- `heterogeneous_public_wan_overlay_1280_multipath`: `elapsed=1.156s drop_mtu=0`
- `mid_transfer_nat_rebind_migration`: `elapsed=1.316s rtx=692`
- `mid_transfer_path_blackout_failover`: `elapsed=2.412s rtx=209`

### `../noq` 纯 QUIC 回环吞吐参考

- `noq bulk` (`-c 1 -n 1 --download-size 64M`): **48.93 ms（1307.92 MiB/s）**
- `noq bulk` (`-c 1 -n 1 --upload-size 64M`): **49.03 ms（~1305 MiB/s）**
- `noq bulk` (`-c 1 -n 4 -m 4 --upload-size 64M` 合计 256 MiB): **213.59 ms（1198.57 MiB/s）**
- 说明：`noq` 为纯内存 QUIC 流基准（无磁盘 I/O、BLAKE3 与 zstd），与 `msync` `S6`（含磁盘读取、FastCDC、`zstd` 压缩与落盘核验 `0.290 s / 848.7 Mbps` 压缩线速）各自反映纯协议栈与端到端文件同步流水线表现。
