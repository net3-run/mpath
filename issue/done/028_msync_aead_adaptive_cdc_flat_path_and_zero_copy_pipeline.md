# Issue 028: `msync` 数据面 AEAD、自适应块长 FastCDC、扁平路径索引与零拷贝流水线

状态：Done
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
   - **目标**：`Path` 改为单一不可变 `Bytes` 扁平路径（保留按路径段字典序比较）+ 索引表 `FileId(u32)`；线缆以 `file_id: u32` 替代每块重发完整路径；将 `--exclude` 下推至 `WalkBuilder::filter_entry` 并并行流式遍历；RBSR 维护子树 XOR 摘要降至 $O(\log N)$；清理已完成条目的 `remote_meta_map`。

3. **自适应 FastCDC 与两阶段签名交换（解除 40 GiB 文件协议上限）**
   - **现状**：固定 64 KiB 分块 + 28B `ChunkMeta`（含冗余 8B `offset: u64`），单个 40 GiB 文件产生 18.3 MiB 签名突破 16 MiB `DECODE_LIMIT_MAX` 直接失败；无旧基线新文件仍全量传输签名；`ManifestBatch` 按条数（256）而非字节预算切分易爆 32 MiB 帧上限；`chunk_file_streaming_with_buf` 单线程 3 遍扫描（Gear + BLAKE3 + `ihash`）+ 12.5% 窗口尾重扫。
   - **目标**：去掉线缆/缓存 `offset: u64`（省 28.6% 空间）；按文件大小自适应 $B_{\text{avg}} = \text{clamp}(\text{next\_pow2}(\sqrt{M} \cdot c), 64\text{ KiB}, 4\text{ MiB})$；仅在接收端存在基线时通过 `GetSig`/`ChunkSig` 按需交换分块；`ManifestBatch` 改按 2 MiB 字节预算切分；保存滚动状态消除尾块重扫并对大文件按条带并行哈希，写入完成 `finalize_part` 时做全文件 BLAKE3 校验防 TOCTOU/mtime 碰撞损坏。

4. **压缩、磁盘 I/O 与端到端零拷贝流水线**
   - **现状**：`slab::compress_owned_with_plan` 对每块执行 **2 次** `classify()`，且变长 FastCDC 导致 `wlog` 在 14..18 频繁抖动触发逐块 `reconfigure` 与 `shrink_to_fit`；`execute_pull`/`apply_manifest_entry_li` 一次性打开全部大文件 FD（>1024 文件触发 `EMFILE`）；端到端 4–6 次整载荷拷贝（`pread -> compress -> encode_wire_frame -> StreamBuf -> decode_bytes -> pwrite`）；`EagerSent` 屏蔽 `ChunkNeed` 在 `MAX_EARLY_DATA_BYTES` 丢包下导致死锁；Server 单请求阻塞读循环、`ComputePool` 大小任务混排、Bidi 半双工、Progress 以线缆压缩字节除逻辑总字节导致 ETA 失真。
   - **目标**：使用 `mzstd` 统一分桶 `wlog`（18/20/21）与可复用 scratch（单次 `classify` + 零逐块 `reconfigure`/`shrink_to_fit`）；限制 `MAX_ACTIVE_LARGE_FILES = 16` 滑动窗口；Linux 优先 `FICLONERANGE`/`copy_file_range` 复用本地旧段，统一由异步队列并发写盘并用 `futimens(fd)` 消除串行 `utimensat`；`StreamFrameMux` 使用 `BytesMut::split_to().freeze()`/`Bytes::slice` 零拷贝移交，引入 `PackNeed` 批量小文件请求、Server/Client 共享非阻塞多流 `TxScheduler`、独立 Scan/Codec 双池与全双工 Bidi；修复 `EagerSent` 超时后 `ChunkNeed { retry: true }` 重传恢复，并将 Progress 切换为逻辑字节 ETA。

## 实现与验收记录

1. **数据面 AEAD + 扁平路径 + $O(\log N)$ RBSR + 流式目录剪枝（Wave B1）**
   - 在 `mpath-obfs` 新增方向性 AES-256-GCM 帧认证与 16 槽位按发送端隔离 `ReplayTable`，经 `ObfsPunchHost::new_aead256`、`mpath-boot::AeadCarrier` 接入 `msync` SSH 引导链路。
   - `msync::model::Path` 重构为单次分配扁平 `Bytes`（保留逐段 `Ord`），同步实现 `msync/src/catalog/{mod,treap}.rs` Deterministic `OrderTreap` 将 RBSR 摘要降至 $O(\log N)$。
   - `IgnoreFilter::stream_walk_parallel` 下推 `--exclude` 至 `WalkBuilder::filter_entry` 并修复多层 `.gitignore` `!negation` 覆盖顺序；及时清理已完成条目的 `remote_meta_map`。

2. **自适应 FastCDC + Wire v3 + 并行条带 BLAKE3 + 全文件校验（Wave B2）**
   - `ChunkMeta` 移除 `offset: u64`（`28 B -> 20 B`），实现 `adaptive_chunk_spec`（40 GiB 自动升至 `(1 MiB, 4 MiB, 8 MiB)`，签名 `< 1 MiB`）、保存 `(scanned_len, hash)` 的零回扫 `StreamingCutter`（与参考 `FastCDC::new` 逐字节一致），以及基于 `blake3::hazmat` 的 4 MiB 条带 4 线程并行哈希与校验。
   - 协议升级 `PROTO_VERSION = 3`：数据路径全面改用 `file_id: u32`；以 2 MiB 预算切分 `ManifestBatch`；无本地基线直走 0-RTT `FullStream`，存在基线时走两阶段 `GetSig`/`ChunkSig`；`finalize_part` 落盘前运行全文件 `VerifyFileBlake3`（校验失败删 `.msync.part.*` 并驱逐中毒 `ChunkCache` 条目）。

3. **零拷贝流水线、双池隔离、非阻塞多流调度与全双工 Bidi（Waves B3a + B3b）**
   - `msync/src/slab.rs` (`WorkerCodec`) 对接 `mzstd` (`FrameFormat::Magicless`)，单次 `classify()` + 分桶 `window_log` + 上限 4 MiB 复用 scratch；`ComputePool` 拆分为独立 `codec_li`（`msync-c*`）与 `scan_li`（`msync-s*`）双池隔离大小任务；`StreamFrameMux::push_bytes` 与 `SyncFrame::decode_owned` 实现零拷贝 `Bytes` 切片交付。
   - `/home/winix/rs/io/hio/hio_fs/src/file.rs` 为 Unix `File<D>` 实现 `AsRawFd`；`msync/src/pipeline/fs_io.rs` 在 Linux 优先尝试 `FICLONERANGE` / `copy_file_range`，并通过 `futimens(fd)` 并发写回 mtime；Watch 目录收集加入 `(dev, ino)` 防符号链接环路保护。
   - Wire 新增 `ChunkNeed::retry: bool` 与 `SyncFrame::PackNeed`（tag 14）；引入共用非阻塞轮询调度器 `TxScheduler` 与 `MAX_ACTIVE_LARGE_FILES = 16` 滑动窗口（Server 复用有界流池规避 `MAX_RX_STREAM` 限制）；客户端 `execute_sync` 统一 Pull/Push 为全双工（仅延迟 `conflict_remap` 重叠写至 Pull 完成后）；服务端增加 `retry_stalled_active_dl` 看门狗、客户端尊重 `retry: true` 与超时重传；`ProgressHandle` 切换为基于 `logical_progress` 统计传输速度与 ETA。

4. **本地测试与微基准验收**
   - `./sh/clippy.sh`：**0 警告、0 错误**。
   - `./test.sh`：**278 / 278 全部通过**（2 skipped，含新增 `adaptive_40gib_chunk_spec_streaming_cutter_and_parallel_blake3`、`finalize_part_rejects_tampered_local_baseline_preserving_mtime`、`watch_collect_dir_guards_against_symlink_loop`、`zero_copy_mux_and_mzstd_worker_codec_roundtrip`、`large_file_sliding_window_handles_over_2000_files_without_emfile`、`eager_sent_drop_recovers_via_retry_chunk_need`、`bidi_full_duplex_and_pack_need_batched_small_files`）。
   - `cargo bench -p msync --bench sync_hotpath -- --quick`：
     - `pack_batch/encode_compress_decode_unpack_256k`：`248.57 µs` / `1005.8 MiB/s`（耗时 `-43.7%` / 吞吐 `+77.7%`）
     - `mux/reassemble_256k_in_4k_chunks`：`5.0436 µs` / `48.415 GiB/s`（耗时 `-61.2%` / 吞吐 `+157.9%`）
     - `catalog/rbsr_summarise_split_root_4096`：`421.86 µs` / `9.7094 Melem/s`（耗时 `-55.9%` / 吞吐 `+127.0%`）
   - 注：`~/.config/action/host.js` 多机全链路 5 场景 `msync` vs `rsync` 实机对比将在完成 `029`/`030` 后统一执行验收。
