# Issue 028: `msync` 数据面 AEAD、自适应块长 FastCDC、扁平路径索引与零拷贝流水线

状态：Todo
优先级：P0
依赖：无

## 竞品与论文对标

- 竞品：`rsync`（pipelined delta）、`rclone`（并行流式遍历 + 目录剪枝）、`croc`（流式超块压缩）、`zsync`。
- 论文：FastCDC (USENIX ATC '16)、VectorCDC (USENIX FAST '25)、Range-Based Set Reconciliation (RBSR / Negentropy)。

## 复杂度分析与优化清单

1. **安全基线：SSH 引导后数据面强认证加密（P0 安全）**
   - **现状**：`bootstrap_client_over_ctl` / `bootstrap_server_over_ctl` 经 SSH 交换 256-bit `secret` 后，数据面仍走 `PlainCarrier` 明文传输且无逐帧 AEAD 认证。
   - **目标**：由 SSH 共享 `secret` 派生方向性 ChaCha20-Poly1305 / AES-256-GCM 密钥注入传输层，消除明文暴露与 `Tombstone`/`ManifestBatch` 伪造风险。

2. **元数据内存与扫描复杂度（$O(N \cdot D) \to O(N\_{\text{kept}} / W)$ 并行流式）**
   - **现状**：`model::Path = Vec<PathComponent(String)>` 在百万文件场景存在每文件 6–8 份副本（~38 次分配、1.5–2+ GiB RAM）；`remote_meta_map` 在 `server/manifest.rs` 永不清理；`IgnoreFilter::scan` 未将 `--exclude` 注入 `WalkBuilder` 目录剪枝且全量收集排序后再哈希，忽略文件缺失 `.gitignore` `!negation` 正确性；`SyncCatalog` `summarise_slice` 为 $O(N \log^2 N)$。
   - **目标**：`Path` 改为单一不可变 `Rc<str>`（平铺路径）+ 索引表 `FileId(u32)`；线缆以 `file_id: u32` 替代每块重发完整路径；将 `--exclude` 下推至 `WalkBuilder::filter_entry` 并并行流式遍历；RBSR 维护子树 XOR 摘要降至 $O(\log N)$；清理已完成条目的 `remote_meta_map`。

3. **自适应 FastCDC 与两阶段签名交换（解除 40 GiB 文件协议上限）**
   - **现状**：固定 64 KiB 分块 + 28B `ChunkMeta`（含冗余 8B `offset: u64`），单个 40 GiB 文件产生 18.3 MiB 签名突破 16 MiB `DECODE_LIMIT_MAX` 直接失败；无旧基线新文件仍全量传输签名；`ManifestBatch` 按条数（256）而非字节预算切分易爆 32 MiB 帧上限；`chunk_file_streaming_with_buf` 单线程 3 遍扫描（Gear + BLAKE3 + `ihash`）+ 12.5% 窗口尾重扫。
   - **目标**：去掉线缆/缓存 `offset: u64`（省 28.6% 空间）；按文件大小自适应 $B_{\text{avg}} = \text{clamp}(\text{next\_pow2}(\sqrt{M} \cdot c), 64\text{ KiB}, 4\text{ MiB})$；仅在接收端存在基线时通过 `GetSig`/`ChunkSig` 按需交换分块；`ManifestBatch` 改按 2 MiB 字节预算切分；保存滚动状态消除尾块重扫并对大文件按条带并行哈希，写入完成 `finalize_part` 时做全文件 BLAKE3 校验防 TOCTOU/mtime 碰撞损坏。

4. **压缩、磁盘 I/O 与端到端零拷贝流水线**
   - **现状**：`slab::compress_owned_with_plan` 对每块执行 **2 次** `classify()`，且变长 FastCDC 导致 `wlog` 在 14..18 频繁抖动触发逐块 `reconfigure` 与 `shrink_to_fit`；`execute_pull`/`apply_manifest_entry_li` 一次性打开全部大文件 FD（>1024 文件触发 `EMFILE`）；端到端 4–6 次整载荷拷贝（`pread -> compress -> encode_wire_frame -> StreamBuf -> decode_bytes -> pwrite`）；`EagerSent` 屏蔽 `ChunkNeed` 在 `MAX_EARLY_DATA_BYTES` 丢包下导致死锁；Server 单请求阻塞读循环、`ComputePool` 大小任务混排、Bidi 半双工、Progress 以线缆压缩字节除逻辑总字节导致 ETA 失真。
   - **目标**：使用 `autozstd` 0.2.1 统一固定分块 `wlog` 与可复用 scratch（并推动消除双 `classify`）；限制 `MAX_ACTIVE_LARGE_FILES = 16` 滑动窗口；Linux 优先 `copy_file_range`/`FICLONERANGE` 复用本地旧段，统一由异步队列并发写盘并用 `futimens(fd)` 消除串行 `utimensat`；`StreamFrameMux` 使用 `BytesMut::split_to().freeze()` 零拷贝移交，引入 `PackNeed` 批量小文件请求、Server 非阻塞并发多流发送、独立 Scan/Codec 双池与全双工 Bidi；修复 `EagerSent` 超过 1 RTT 后的 `ChunkNeed` 重传允许位。

## 正确性与性能验收

- **正确性测试**：>2000 大文件（`EMFILE` 防护）、模拟 40 GiB sparse 元数据/分块（验证自适应块长签名 < 1 MiB）、`EagerSent` 丢包重传恢复、本地篡改基线块 `finalize_part` BLAKE3 拦截、`--exclude` 嵌套 `!negation` 测试、Watch 模式防符号链接环路。
- **性能基准**：在 `~/.config/action/host.js` 多机公网与局域网链路实测 5 类场景（不可压缩、可压缩、万级小文件、尾/中增量、超大单文件），全量 SHA256 一致且相对 `rsync -a/-az` 吞吐及内存占用（RSS 峰值）达到 SOTA。
