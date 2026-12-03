# Issue 034: `msync` 安全闭环、扁平静态索引、单遍并行 FastCDC 与真零拷贝 `io_uring` 流水线

状态：进行中（安全/索引/单遍 CDC 已完成）
优先级：P0
依赖：`031`、`032`、`033`
正交修改范围：`msync/`

## 竞品与学术论文对标

- 竞品：`rsync`（pipelined delta + `--links`/`--perms`/`--sparse` 元数据语义）、`rclone`（并行过滤与流控）、`croc`、`zsync`。
- 论文 / 算法：FastCDC (USENIX ATC '16)、UltraCDC 零全同页快速跳过 (IEEE IPCCC '22)、Range-Based Set Reconciliation（Prefix-Sum / 静态有序数组取代指针树，对标 Negentropy）、Linux `openat2(RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`、Linux `io_uring` `fallocate`/`fadvise`/`SEEK_DATA`/`SEEK_HOLE`。

## 问题剖析与 SOTA 优化方案

### 1. `[P0]` 安全漏洞与数据一致性/死锁隐患

1. **非 SSH 模式明文裸奔 & 硬编码默认密码**（`msync/src/engine/mod.rs:149-188, 220-237`、`engine/session/connect.rs:31-42`、`runner/mod.rs:15, 462-467`）：028 仅给 SSH 引导接入 `AeadCarrier`，`serve`/`push`/`pull`/`sync`/`SubscriptionSession` 仍裸跑明文，中间人可伪造 `Tombstone` 清空目标目录；未传 `--secret` 还静默回退 `b"msync-default-secret"`。应接入 `031` `ObfsLink`（`Aegis128L` / `Aes256Gcm`），并强制要求显式 `--secret`/`--secret-file`（或临时密钥 / 显式 `--insecure-dev-secret`）。
2. **密钥 `Debug` 泄露与内存未擦除**（`bootstrap.rs:90, 106`、`auth.rs:112-118`）：`SyncSetupReq` 与 `StandaloneSecretAuth` 直接 `#[derive(Debug)]` 打印 32 B 密钥且未清零。应改为脱敏 `[REDACTED]` + `Drop` volatile zeroize。
3. **Symlink 逃逸 TOCTOU**（`space.rs:239-289`、`fs_io.rs:115, 391, 457`）：`symlink_metadata` + `open` 存在 TOCTOU 且 `verified_dir_set` 永不失效，会话中途父目录被换 symlink 可越权读写根外任意文件。应在 Unix 持有根目录 `root_fd`，统一走 **`openat2(root_fd, rel, RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS)`**（老内核降级逐级 `openat(O_NOFOLLOW | O_DIRECTORY | O_CLOEXEC)`），同时省去 `verified_dir_set` 与重复路径 `lstat`。
4. **看门狗、挂起与 OOM DoS 修复**：
   - Client 侧补齐与 Server 共用的 `retry_stalled_active_dl`；删去 Server `server/mod.rs:198` 的全局 `!decompress_inflight.is_empty()` 门控（改为按文件独立计时），`FullStream` 停滞（`server/mod.rs:224`）先发 `GetSig` 精准补缺而非重传整文件。
   - 修复 `handle_pack_need`（`server/handler.rs:224-230`）遇刚变大的文件静默跳过导致 Client 永久挂起；明确拆分空 `ChunkSelection::IndexList` 语义（`server/handler.rs:267`、`client/transfer.rs:747`）。
   - `early_data_map`（`rx_chunk.rs:121-132`）增设最大帧数上限 `MAX_EARLY_FRAME_CNT = 4096` 防 0-byte 帧 OOM，已完成文件直接跳过偏移线性扫描；将 `build_io_runtime` 移出 `run_serve_notify` 会话 `loop`（`runner/mod.rs:225, 256`）。
   - 为 `ActiveFileDownload` 补齐 `Drop` 清理孤儿 `.msync.part.*`，并利用确定性 `.msync.part.<digest16>.<name>` + `.msync/resume/` 已收位图实现大文件断网断点续传。

### 2. `[P0]` 扁平静态 `SyncCatalog` 消除百万文件 1.2 GiB 堆分配与零改动 $O(N \log N)$ 退化

- **现状与剖析**：
  - `SyncCatalog` 同时持 `BTreeMap<Path, CatalogEntry>` + `OrderTreap`（每节点 192 B `Box<Node>`，1M 文件即 100 万次单独堆分配、2800 万次 cache miss）+ `TransferCtx` 4 个双向 `file_id` Map，1M 文件峰值 RAM 达 **1.0–1.2 GiB**（400–500 万次分配）；`split_slice_fast`（`catalog/mod.rs:355-359`）分裂 16 路竟走 32 遍全树下降；`iter_slice` 变为 $O(K \log N)$；多 subspace 时 `covers_all_entries` 退化全扫。
  - **严重退化**：`server/handler.rs:127-135` 在根节点摘要全等后，仍然遍历全树调用 `baseline.set(to_owned(), ...)`，使 100 万零改动文件 RBSR 瞬间退化为 100 万次堆分配！`server/mod.rs:820-848` 连算两次全树摘要；`Path::cmp`（`model.rs:374-379`）每次节点比较都在跑 `split('/')` 迭代器。
- **SOTA 方案**：
  - 将 `SyncCatalog` 重构为 **紧凑扁平排序主表 `entries: Vec<CatalogEntry>`（下标 `+ 1` 直接充当 `file_id`！）+ 排序索引 `order_idx: Vec<u32>` + 前缀摘要 `prefix_sum: Vec<Summary>`**（或 16 叉 Arena B-Tree）。`summarise_slice` 仅需 2 次二分 + 1 次区间差分；`split_slice(k)` 降为 $O(k)$ 直接下标切片；`iter_slice` 变为 $O(K)$ 连续切片直访；1M 文件内存由 ~658 MiB 相关结构压缩至 ~220 MiB（3 次连续 `Vec` 分配）。
  - 零改动 RBSR 匹配时保留已有增量基线不再全量遍历 `baseline.set`；复用 `server/mod.rs:820` 的统计结果给 `SyncStats`。
  - 利用路径禁用 `\0` 不变量，将 `Path::cmp` 改为首个不等字节处把 `b'/'` 映射为 `0u8` 的单遍对比（快 5–10×）；`Summary` 实现 `Copy`，`EntryFingerprint::xor` 改 4×`u64` 异或。

### 3. `[P0]` 单遍 4-Lane 条带并行 FastCDC + BLAKE3 + `ihash128` 融合引擎

- **现状与剖析**：`msync/src/chunk.rs:352-745` 对 `>= 16 MiB` 文件打开同一文件 **2 次**、派生 1 + 4 = **5 个无亲和性 OS 临时线程** + 分配 1 MiB 堆缓冲，**从磁盘读 2 遍全文件**；`< 16 MiB` 文件单核串行扫描 **3 遍**（Gear -> BLAKE3 -> `ihash128`）并滑窗 `copy_within` 高达 7 MiB；`StreamingCutter::next_cut` 用带边界检查的标量 `while` 索引（仅 ~3.5 GiB/s）；`fastcdc = "5.0.0"` 仅用来取 256 项 Gear 常量表。
- **SOTA 方案**：
  - **单遍融合读盘（1× 磁盘读）**：利用固定 `scan_li`/`codec_li` 工作池和预分配缓冲，每次读入 4 MiB（BLAKE3 子树对齐）条带并在 L2/L3 缓存热态下**单遍同步算出** BLAKE3 CV、FastCDC 切点（含 `max_size` 接缝重锚，与 `FastCDC::new` 100% 逐字节一致）与 `ihash128`，完全消灭临时 OS 线程与双遍 I/O。
  - `StreamingCutter` 内核 4/8 字节展开 + `get_unchecked`（消除每字节 4 次越界检查），结合 UltraCDC 风格 `fearless_simd` 64 B 零/同值页快速跳过，对零填充块提速 3–5×。
  - 内联 256 项静态 Gear 表，彻底移除 `fastcdc` 依赖。

### 4. `[P0]` 端到端零拷贝传输 & 真异步非阻塞 `io_uring` 磁盘 I/O

- **TX/RX 零拷贝**：
  - TX 读盘直接预留 `DATA_FRAME_HDR_RESERVE = 64 B` headroom（`async_read_slice_file`）；`Type::Raw` 原地前写帧头直发；`Type::Zstd` 由 `WorkerCodec` 调用 `mzstd::compress_to_uninit`（支持 `(level_idx, wlog)` 3 槽位缓存消 `reconfigure` 抖动，Known-size `decompress_into` 消二次扩容拷贝），消除当前 `to_vec()` + `encode_wire_frame` **2 次整块 `memcpy` 和 8 MiB 无谓清零**。
  - RX 将 `STREAM_BUF_RETAIN_CAP` 动态放宽至 `4 MiB`（配全池上限）消除高频 `mmap/munmap`；配合 `032` `mpath-core` 无序流合并交付/批量收包，将 4 MiB 帧的 3,400 次逐碎片通道搬运压至直接命中 `push_direct_owned`。
- **Core 0 去阻塞 & `hio::fs` 特性落地**：
  - 将 `try_reflink_span`/`try_kernel_copy_spans`（`FICLONERANGE`/`copy_file_range`）移出 Core 0 放入异步 disk worker 池；用 `hio::fs::read_dir_bulk` / `openat2` 替代同步 `symlink_metadata`。
  - `finalize_part` 从同步阻塞 `.await` 改为非阻塞状态机 `verifying_part_map`；`FullStream` 接收写盘时流式增量计算 `blake3::hazmat` CV，**省去 40 GiB 新文件写入后再全盘回读验证的一遍磁盘 I/O**。
  - 调用 `hio::fs::File::allocate(0, total_len)`（`OP_FALLOCATE`）预分配连续盘区防碎片与中途 ENOSPC，读写大文件全量开启 `File::advise(..., Advise::Sequential)` 与滑窗每 32 MiB `Advise::DontNeed` 防止刷爆宿主机 Page Cache。
  - 读写盘由串行 QD=1 升级为 `spawn_local` 有界并发队列（QD=16–32），Linux 补齐 `SEEK_DATA`/`SEEK_HOLE` 稀疏空洞探测与 `FALLOC_FL_PUNCH_HOLE`，支持 POSIX 权限位（`fchmod`）、空目录与受 `openat2` 约束的安全符号链接（对齐 `rsync -a`）。

### 5. `[P1]` 流控背压、自适应压缩反馈矫正、字典化 `PackBatch` 与 WAL 增量缓存

- **调度与背压**：`TxScheduler::pump_submit` 检查 `conn.stats().send_queue < max(4 * bdp, 4 MiB)` 防慢速 WAN 下塞满 1 GiB TX 队列与 Bufferbloat；动态调节 `MAX_ACTIVE_LARGE_FILES`（4..64）；`PackNeed` 引入滑动并发窗口；`SubscriptionSession`（`session/handler.rs`）迁入 `TxScheduler`。
- **`autozstd` 自激振荡矫正与小文件字典**：链接容量喂入 **`max(delivery_rate_bps, pacing_rate_bps)`** 防低 CPU 压缩误拉低带宽估计导致死循环；耦合 `srtt`/`loss_ppm`/`send_queue` 动态调整 `NetSignal::{bw_weight, max_encode_us}`；`group_small_entry_li` 按 `(ext_bucket, parent_dir, name)` 排序聚批（高熵已压缩扩展名直接 0-CPU 跳过，同扩展名源码共享 `mzstd` Raw/Zstd `CDict`/`DDict` 压降线缆 15–35%）。
- **持久化缓存 (`ChunkCache` / `BaselineMap`)**：增加 16 B `ihash128` 校验尾 + `sync_data` + `sync_dir` + `.msync/state.lock` (`File::try_lock`) 防掉电损坏与并发写丢；主表与 `chunk_li` 分离懒加载 + 小增量 WAL 追加（1M 条目加载从全量反序列化降至 `< 15 ms`）+ 全扫后过期条目 GC + 精确预设容量消 9 次 rehash + 复用 `WillowPath`；`finalize_part` 驱逐单条目不再全量重写整库。
- **去除 `ignore` (`regex-automata`) 与增量 Watch**：用确定性 zero-regex gitignore/glob FSM（约 200 行支持 `**`/`!negation`）+ `hio::fs::read_dir_bulk` 彻底替代 `ignore` crate（消除 `regex-automata` 等 ~15 个传递依赖与二次 `.gitignore` 解析）；`runner/watch.rs` 复用长连接 `SubscriptionSession` 与增量事件扫描、缓存父目录规则链。

### 6. `[P2]` 对照 `skill/rust.md` 代码与接口全面精炼

- **JSON/格式化/时间戳/枚举**：`msync/src/json.rs:20-47`、`runner/mod.rs:151-190` 迁至 `sonic-rs`；`progress_fmt.rs` 改单缓冲 `itoa`/`zmij`；协议与 CLI 枚举引入 `strum`；看门狗时间改 `coarsetime`。
- **拆大与去重**：拆分 `model.rs`（887 L）、`server/mod.rs`（880 L，消解 624 L `run_server_conn`）、`chunk.rs`（853 L）、`client/transfer.rs`（814 L，消解 375 L `execute_sync`）、`ctx.rs`（731 L）、`common/transfer.rs`（676 L）；合并 Client/Server 重复 `wait_*`、握手机制及假 `ErrorMsg` `VecDeque` 占位写法；删旧阻塞 `stream_file_chunk_li`。
- **依赖与接口收敛**：`mpath-pubip` 设为 `optional` 并归入 `cli` feature，`hio/watch` 与 `hio/ext` 精准按 `cli`/`not(unix)` 门控；将 828 处 `pub` 与 `lib.rs` 60+ 二次导出收敛为最小高层 API；全面清理复数命名（`SyncStats`、`ClientStreams`、`*_bytes` 改 `_byte_cnt` 等）。

## 正确性与性能验收

- **正确性测试**：
  1. 非 SSH 模式全载荷抓包/篡改拒绝测试（无密钥/篡改 `Tombstone` 被 AEAD 拦截）、`Debug` 脱敏断言、symlink 逃逸 `openat2` 拒绝测试。
  2. 断点截断 `chunk_cache.bin`/`baseline.bin` 校验失败回退恢复测试、`.msync.part.*` 崩溃清理与断网断点续传测试。
  3. 10 万小文件（含中途文件暴增 `> SMALL_FILE_MAX`）`PackNeed` 无挂起、0-byte `early_data_map` DoS 上限、稀疏文件 `SEEK_HOLE` 保留空洞、POSIX `+x`/symlink 保真及双端 40 GiB 无回读一致校验。
- **性能基准**：
  - `catalog/rbsr_summarise_split_root_4096` 从 `421.86 µs` 降至 **`< 40 µs`**（`> 10×`）；100k–1M 文件零改动 RBSR 为严格 $O(1)$，峰值 RSS 降低 **`> 55%`**。
  - 新增 64 MiB 单遍并行 CDC+哈希基准：总耗时 **`-45% ~ -60%`**，磁盘读字节减半。
  - `pack_batch` 与 4 MiB 端到端回环传输吞吐提升 **`+30% ~ +60%`**；`S3_many_small` 混合语料线缆体积再降 **`15%–35%`**；多机 5 场景 WAN 实测全面领先 `rsync`。

## 代码规范与工程门禁

- 严格遵守 `clippy.toml` 与 `./skill/rust.md`，验证 `./sh/clippy.sh` 0 警告、`./test.sh` 全绿、`cargo shear` 无未用依赖、`msync` 不再包含 `regex-automata` / `fastcdc`。

## 本轮进展（2026-11-28）

- 非 SSH 链路强制共享密钥，方向性 AES-256-GCM，`Debug` 脱敏与 `Drop` 清零，`--insecure-dev-secret` 显式降级。
- 路径解析使用 `openat2(RESOLVE_BENEATH|NO_SYMLINKS)`，其它平台逐级 `O_NOFOLLOW` 拒绝符号链接逃逸。
- 扁平有序索引加前缀和，`from_entry_li` 去重，修复换序 `put/remove` 后前缀和失步与空索引越界。
- 内联 FastCDC 单遍读盘完成分块、`ihash128` 与整文件 BLAKE3；长度变化返回错误。
- 64/64 测试通过。剩余：`io_uring` 零拷贝 TX/RX 与 hio fs 集成、全 fd 相对 IO 消除 TOCTOU。

## loop round 1（子代理 opt-msync，2026-11-28）

- 停滞下载重试抽为 `StalledRetry`：Client 补齐 `retry_stalled_pulls` 与 Server 对等；Server 改为按文件计时，去掉 `!decompress_inflight.is_empty()` 全局门控。
- `FullStream` 停滞先发 `GetSig` 精准补缺，不再整文件重传；`ActiveFileDownload` 记录每文件解压在飞数。
- `PackNeed` 命中已长大文件时返回显式 stale 列表并回 `ErrorMsg 409`（`Error::PackNeedStale`），不再静默跳过导致 Client 永久挂起；空 `IndexList`/全零 bitmask 不再退化成整文件重传。
- `build_io_runtime` 移出 `run_serve_notify` 循环复用；补充 `.msync.part.*` 清理与恢复回归测试（69/69 通过）。

## loop round 2（子代理 r2-msync，2026-11-28）

- **finalize 校验**：落盘前对 staging 文件复核 `ihash128` 与长度，损坏即丢弃并重传，避免半写文件进入 catalog。
- **状态缓存封印**：`state` 缓存追加 16 B `ihash128` 尾并在加载时校验，`sync_data`+`sync_dir` 保证重命名持久；`.msync/state.lock` 用 `try_lock` 实现单写者，第二个进程快速失败而不是互相覆盖。
- **提交背压**：`pump_submit` 以 `max(4×BDP, 4 MiB)` 限制在飞提交数，避免大文件把队列打爆。
- **review 修复**（另一会话审计发现）：空 `IndexList`/全零 bitmask 不再退化成整文件重传；`PendingSig` 增加 `sent_at`/`retry_cnt`，丢失的 `ChunkSig` 指数退避重发 `GetSig`，耗尽后返回 `SigExpired`；重试控制帧不再刷新进度看门狗，冻结传输仍按 `stall_timeout` 中止。
- 测试：`msync` 83/83，含空索引、全零位图、`FullFile` 全分块、GetSig 退避/耗尽、finalize 损坏拒绝。
- 剩余：WAL/journal 与懒加载 catalog、陈旧分块 GC、`io_uring` 零拷贝 TX/RX。

## loop round 3（子代理 r3-msync，2026-11-28）

- **崩溃一致的分块缓存日志**：新增 `cache_store.rs`，每条记录 `u32 len | body | ihash128` 追加写并 `fsync`，重放遇到撕裂尾帧即停在最后完整记录，随后原子 checkpoint 并截断日志；chunk blob 以 BLAKE3 内容寻址分片写入且在日志记录之前落盘，重放不会指向半写数据。
- **懒加载**：`ChunkCache` 扁平索引只保留每文件元数据（mtime/size/avg/root digest/blob key/count），分块列表按需经有界 LRU 水合；`get_entry`/`get_if_fresh` 返回 owned `FileChunkIndex`，GetSig/NeedPack 语义不变。
- **GC**：`gc(root, dry_run)` 删除无引用 blob 并返回统计，`save_local_state` 在 checkpoint 后做非致命清扫。
- 测试：`tests/cache_wal.rs` + 单元测试共 7 个（撕裂尾帧重放得 a+b 丢 c、校验和损坏停在最后好记录、二次打开幂等、LRU 水合等价、GC 保留存活块），`msync` 90/90。
- 已知边界（下一轮）：macOS 用 `fsync` 而非 `F_BARRIERFSYNC`（掉电不保证刷盘，进程被杀安全）；`SyncCatalog` 仍按会话重建未持久化、`BaselineMap` 仍整文件原子写；`ChunkCache::open` 自愈未持 `.msync/state.lock`；GC 每次保存全分片目录扫描。

## loop round 4（子代理 r4-msync，2026-11-28）

- **BaselineMap / SyncCatalog 持久化**：复用 `cache_store` 的记录帧（`u32 len | body | ihash128`）。`BaselineMap` 原子 checkpoint `baseline.bin`（write+fsync+rename+dir sync），`baseline.log` 只追加增量（`set`/`remove` 合并），重放遇撕裂/坏校验尾即回退到最后一个 checkpoint 并折叠、截断；4 MiB 自动 checkpoint。`SyncCatalog` 同样得到 `catalog.bin`/`catalog.log` 与 `CatalogEntry` 编解码（重算 chunk 偏移与指纹），`to_bytes`/`from_bytes`/`load`/`save`/`replay`/`checkpoint`。
- **单写者**：`ChunkCache::open` 在重放/自愈前用 `try_lock` 拿 `.msync/state.lock`，第二个打开者返回 `Error::StateLocked`；`StateLock` 存于 `CacheIo` 随缓存 drop 释放，`checkpoint` 惰性获取；全新根与 warm dry-run 不创建 `.msync/`。
- **增量 GC**：`ChunkCache` 维护 `key_ref_cnt` 与 `dirty_shard`；`gc_dirty(root, dry_run)` 只扫变更分片，`gc(root, dry_run)` 保留全量清扫；`save_local_state` 改为 `checkpoint` + `gc_dirty`。
- 测试：95/95（新增 baseline/catalog 撕裂尾回退、二次打开拒绝/释放后成功、增量 GC 等于全量且保留存活 blob、checkpoint 清空三类日志）。
- 遗留：Catalog 持久化目前只是被测试的原语，引擎仍按会话重建（无 warm-start 消费者）；`.msync/` 不存在时跳过加锁（首个 checkpoint 前的新建竞争仍在）；macOS 仍用 `fsync`（进程崩溃安全、掉电不保证）；崩溃在 blob 写与日志追加之间留下的孤儿需显式 `gc` 回收。

## loop round 5（子代理 r5-msync，2026-11-28）

- **warm start**：`SyncCatalog::retain_fresh(root)` 丢弃 size/mtime 不匹配的条目与复活路径的墓碑（并记日志）；`load_local_state` 现返回 `(ChunkCache, BaselineMap, SyncCatalog)`；`merge_scan` 复用完全一致的持久条目、整树未变时零重建零日志，变更/消失路径记入日志待下次保存。`TransferCtx` 仅对未限定根的普通会话采用整树快照（scoped subdir 与 watch 会话保持会话内 catalog，不覆盖整树）。
- **掉电屏障**：唯一 macOS `unsafe` helper `full_fsync`（`fcntl(F_FULLFSYNC)`，EINVAL/ENOTSUP 回退 `fsync`）；日志用 `sync_file_durable`，checkpoint/index/dir 用 `sync_file_all_durable`。chunk 记录改为每记录页缓存持久、checkpoint 时屏障，避免每记录 F_FULLFSYNC 让 2050 文件测试超时（批处理后 12.1/14.2 s，与基线相当）。
- **崩溃孤儿清扫**：`<root>/.msync/clean` 干净退出标记（durable 写入），`ChunkCache::open` 消费之；缺失时把 256 个分片全标脏，使首次保存的 `gc_dirty` 回收「blob 已写、日志未追加」留下的孤儿；`.msync/` 不存在时不写标记（dry-run 目标保持干净）。
- 测试：`msync` 100/100（warm merge 等于重建、retain_fresh、真实 load/save 路径、clean 标记有/无的孤儿行为、durable barrier 真实 fd）。
- 遗留：`SyncCatalog::load` 打开时会重放/压缩日志（dry-run 触碰既有 `.msync/` 可能重写 catalog 日志）；订阅/连接会话会读但不采用 catalog；mtime+size 仍是新鲜度判据。

## loop round 6（子代理 r6-msync，2026-11-29）

- **移除 `ignore` 依赖**：新增 `ignore/glob.rs` 零正则 FSM（`*`/`?`/`[...]`/段落级 `**`/`!` 取反/前导 `/` 锚定/尾部 `/` 目录限定），`ignore/filter` 改为把树按子树切成互不重叠的 `WalkUnit`，由固定线程数并行 DFS 并通过 `hio::chan` 流式回传；单文件根（`push` 单文件）单独处理。`Cargo.toml` 不再含 `ignore`/`regex-automata`，`cargo shear -p msync` 无问题。`sync_policy`、`sync_audit_fix` 的 gitignore/取反/父目录剪枝与 `.msync.ignore` 测试全绿。
- **依赖收敛**：`mpath-pubip` 改为 optional 并归入 `cli` feature；`--no-default-features --lib` 编译与 clippy 均干净。`fastcdc` 仍被 `tests/sync_audit_fix.rs` 使用，保留为 dev-dependency。
- **只读状态加载**：新增 `ChunkCache::open_read_only`、`BaselineMap::replay_read_only`、`SyncCatalog::load_read_only`；`TransferCtx::init` 接收 `read_only = cfg.dry_run`，读路径不取写锁、不截断 WAL、不 checkpoint、不消费 `.msync/clean`。新增 `warm_catalog_state::read_only_load_leaves_existing_state_untouched`，对既有 `.msync/` 逐文件比对 length/mtime/`ihash128` 与目录项。
- **warm start 消费**：`SubscriptionSession::connect` 对未限定根会话调用 `adopt_warm_catalog` 并改用 `merge_scanned_catalog`，订阅/连接会话也能复用持久 catalog；`subdir`/watch 的 scoped 语义保持不变。
- **hio fs I/O 落地**：staging part 打开后 `File::allocate(0, total_len)`（失败仅 debug 日志）并 `Advise::Sequential`；发送端大文件（≥8 MiB）打开后同样提示顺序读。全零 chunk 用 `fallocate(FALLOC_FL_PUNCH_HOLE|KEEP_SIZE)` / macOS `F_PUNCHHOLE` 打洞，失败回退普通写，稀疏源在落盘后保持稀疏。`hio_fs` 未暴露 `SEEK_DATA`/`SEEK_HOLE`，因此以「零块打洞」等价保留空洞，未直接调用 lseek。
- **RSS 收紧（审计）**：`StreamFrameMux` 的保留流上限 8→4（重组缓冲上限 32→16 MiB）；1.15 GiB 峰值 RSS 主要来自 `hio` 接收页池与在途窗口，mux/`STREAM_BUF_RETAIN_CAP` 已受限，未再下调网络窗口以免伤吞吐。
- **测试外迁与拆文件**：`src/` 内 `#[cfg(test)]` 清零，6 个内联模块与 glob 语义测试迁入 `tests/`（`state_integrity`、`cache_store_journal`、`chunk_selection`、`stalled_sig_retry`、`tx_backpressure`、`warm_catalog_state`、`ignore_glob`）；新增 `#[doc(hidden)] pub mod test_support` 只导出测试所需符号。所有 >600 L 文件拆为 <500 L 子模块：`chunk/`、`catalog/{index,store,codec}`、`model/{entry,rbsr}`、`engine/common/ctx/{ids,state,scan,io}`、`engine/client/transfer/{pull,execute,select}`、`engine/server/{run,dispatch}`、`engine/common/transfer/{single,pack}`、`cache_store/{wal,blob}`、`ignore/filter/{walk,scan}`、`pipeline/fs_io/{copy,part,os}`。
- **门禁**：`cargo fmt`；`cargo clippy -p msync --tests --all-targets --all-features -- -D warnings`；`cargo clippy -p msync --no-default-features --lib -- -D warnings`；`cargo nextest run -p msync` 104/104（`pinned_blocking_runtime_smoke` 在全量并发下偶发 60 s 超时，单跑 0.13 s 通过）；`cargo shear -p msync` 干净；`cargo bench -p msync --bench sync_hotpath -- --quick` 正常（`cdc/single_pass_fastcdc_64mib` 863 MiB/s、`mux/reassemble_256k_in_4k_chunks` 18.4 GiB/s、`pack_batch` 574 MiB/s）。
- 遗留：mtime+size 仍是新鲜度判据；稀疏仅覆盖全零 chunk，未按 `SEEK_HOLE` 逐段下发；RSS 未做端到端 1.15 GiB 复测（`sh/profile.sh bench` 需真实多机/长时负载）。

### loop round 6 审查修复（子代理 review，2026-11-29）

- **macOS `F_PUNCHHOLE` 结构体**：按 SDK `fpunchhole_t` 补回 `fp_flags`/`reserved` 两个 `u32`（`{u32,u32,off_t,off_t}`），修正原先 16 B 结构导致内核对错误区间打洞/越界读栈的问题。
- **dry-run 扫描写盘**：`ChunkCache` 增加 `read_only` 标记，只读句柄的 `upsert` 只把 chunk 列表留在内存、`append`/`maybe_compact`/`checkpoint`/`ensure_state_lock` 全部短路；`e2e_sync::dry_run_and_exclude_end_to_end` 新增断言源目录不出现 `.msync/`。
- **`**` 指数回溯**：`path_match` 在 `**` 段数 >1 时改用 O(m·n) 自底向上可达表，单 `**` 仍走线性递归；未闭合 `[` 按字面 `[` 匹配（对齐 git）。
- **并发写者**：`load_local_state` 不再吞掉 `ChunkCache::open` 的 `Error::StateLocked`，第二个写者快速失败，避免绕过锁改写 baseline/catalog。
- 门禁复跑：`fmt`、两种 clippy、`nextest -p msync` 104/104、`cargo shear -p msync`。
- 遗留（非本轮）：非 UTF-8 文件名仍静默跳过；`ChunkCache::open` 其它读错误仍回退空缓存。

## loop round 7（子代理 r7-mock-dedup，2026-11-29）

- **Mock SSH 去重**：`msync/tests/e2e_sync.rs`（1437 行）拆为 `tests/e2e_sync/{main,common,local,ssh}.rs`；SSH 用例改用 `mpath_ssh::test_util::{MockSshServer, MockIdentity}`，删除本地 `MockSshBuf`/`MockReader`/`MockGcmCipher`/`derive_kex_bytes` 与手写 KEX/userauth/通道桥（约 440 行），保留 push/pull、`tcp_only`、缺失远端二进制 exit 127 的全部断言。
- **dev-dependencies 收敛**：移除 `aes-gcm`、`sha2`、`signature`、`ssh-encoding`、`ssh-key`、`x25519-dalek`，改为 `mpath-ssh = { path = "../mpath-ssh", features = ["test-util"] }`；`mpath-ssh` 仍为 optional `cli` 依赖，`--no-default-features --lib` 不启用 `test-util`。
- **门禁**：`cargo fmt --check`、clippy（all-targets/all-features 与 `--no-default-features --lib`）、`nextest -p bbb -p msync -p mpath-ssh` 151/151、`cargo shear` 干净；`msync/src` 无 >600 行文件、无 `#[allow]`、无内联 `#[cfg(test)]`。
