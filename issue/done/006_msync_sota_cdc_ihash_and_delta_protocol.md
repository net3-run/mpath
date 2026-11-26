# 006 `msync` SOTA VectorCDC/`ihash` 引擎、`mtime`/RBSR 修复与精简协议帧

状态：Done（核心 P0 完成；见下文验收结果）
前置依赖：`003`, `004`

## 论文依据与工程目标

- 参考论文：**FastCDC (USENIX ATC '16)**、**UltraCDC (IPCCC '22)**、**SuperCDC (IEEE ICCD '22)**、**VectorCDC (USENIX FAST '25: VRAM/VAE 通过极值/范围 SIMD 向量扫描达 13–30 GB/s)**，结合 **`ihash 0.2.3`**（`fearless_simd` 20–40 GB/s）优化内容分块与增量摘要，目标是降低端到端 CPU 开销并达到各自场景 SOTA 吞吐。

## 关键 BUG 与性能缺陷修复清单

1. **修复二次同步 100% 退化 BUG（`mtime` 未写回 + RBSR 指纹混入 `subspace`）**：
   - 接收落盘后通过 `file.set_modified(remote_mtime)` 同步磁盘修改时间（或将落盘后真实本地 `fstat` mtime 写入 `ChunkCache`），确保二次同步 `ChunkCache::get_if_fresh` 命中。
   - `EntryFingerprint::of` 仅基于内容与路径键 `(path, payload_len, payload_digest)` 计算，禁止混入双方不同的 `subspace` 与未对齐本地写时刻，避免无变更目录每次全树分裂重发 manifest；入库时缓存 `EntryFingerprint` 并预计算域分离密钥，不再每条重做 BLAKE3 key derivation。
2. **消除目录双遍遍历**：
   - 合并 `IgnoreFilter::preload_gitignore` + `walk`（`scan_tree_inner` 与 `watch`）为**单次遍历**，直接节省 50% `stat`/`readdir`。
3. **重构 SOTA 分块与哈希引擎（消去 6 重拷贝 + 双遍 BLAKE3 + 全盘重读）**：
   - 删掉 `BufReader(256 KiB) + StreamCDC(256 KiB)` 每块 `alloc + copy_within` 6 重拷贝风暴，改为 worker 复用 `2 MiB` 滑动缓冲 + `>= 1 MiB` 文件零拷贝 `mmap` 分块（配合基准实测调优）。
   - 研究并接入/自研 **VectorCDC (VRAM)** 或对比实测 **SIMD 极值切分 vs FastCDC-2020** 在真实语料上的切分速率（GB/s）与增量复用率，选出耗时最短且复用率不降的 SOTA 算法。
   - 块指纹切换至 **`ihash::hash128`**（或 `ihash::hash256`）替代每块重复 BLAKE3；文件完整校验采用 **Chunk Merkle 根**（或在流式热缓存内单遍协同计算），彻底消灭接收端 `VerifyFileRoot` 二次全盘重读（且不再同步阻塞 Core 0 `recv_job`）。
4. **精简 `ChunkMeta` 与热路径线缆帧，减少 RTT**：
   - `ChunkMeta` 删除冗余 `offset: u64`（连续分块前缀和），并用 `ihash128`（16B）+ varint 长度将每块线缆开销从 44B 压至 ~19B（减半）。
   - `DataFrame` 去掉每块重复携带的全路径 `WillowPath`、`offset`、`raw_len`、`chunk_digest`，改为 `(req_id, chunk_index, comp_type, payload)`。
   - 增加 `SyncFrame::SmallNeedBatch` 消除小文件万级 `ChunkNeed` 帧与服务端 `2ms` 人为凑批停顿。
   - `RBSR_BRANCH_FACTOR` 升至 `16`、`RBSR_LEAF_MAX` 升至 `256`~`512`，将 10 万文件收敛轮次压到 <= 2 RTT；修复 `SyncCatalog::iter_slice`/`split_slice` 为 `BTreeMap::range(..)` $O(\log N + K)$ 查询；不再在每轮批处理尾部排空 `decompress_inflight`，保持网络与多核解压/写盘持续流水线重叠。
5. **Runtime 与 Watch 统一**：
   - `run_serve_notify` 将 `build_io_runtime` 移出会话循环跨会话复用；用 `qio::watch` + `SubscriptionSession` 替代 `runner/watch.rs` 的 200ms 轮询双遍历。

## 验收标准

- 本地新增 Micro-bench 验证分块吞吐（GB/s）与增量对比开销；对比改动前 CPU 时间大幅降低。
- 二次增量（零改动与小改动）实现 `ChunkCache` >99% 命中与极简 RBSR 往返，全量 `test.sh` 通过。

## 完成情况

- 修复 `pipeline::set_file_mtime` 在接收端（含只读文件 POSIX 只读句柄 `set_modified`）写回源端 `mtime`；`EntryFingerprint::of_catalog` 严格基于 `(path, tombstone, payload_len, payload_digest)` 并于入库时缓存。
- 合并 `IgnoreFilter::preload_gitignore` 与目录树遍历为单遍 `scan`。
- 切换 2 MiB 可复用滑动窗口零拷贝 CDC + `ihash::hash128` 块指纹，取消接收端全盘重读；调整 `RBSR_BRANCH_FACTOR = 16`、`RBSR_LEAF_MAX = 256`、`BTreeMap::range` 有序索引（含非法反向范围防护）与持续解压写盘流水线。
- 新增 `scenario_6_unchanged_secondary_pull_hits_cache` 与 `rbsr_tombstone_differs_from_empty_file_and_handles_inverted_slice` 回归验证。
