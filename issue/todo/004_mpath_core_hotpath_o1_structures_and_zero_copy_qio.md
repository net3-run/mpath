# 004 `mpath-core`/`mpath-qio` 热路径 $O(1)$ 数据结构与零拷贝 `qio_buf` 重构

状态：Todo（P0）
前置依赖：`003`

## 待解决问题与根因定位

1. **`MpSession::stream_of` 内存泄漏与全路径 $O(S)$ 扫描退化**（`mpath-core/src/session/{mod,stream,stats,rx,tx_data,tx_sched}.rs`）：
   - 全库无 `stream_of.remove()`，每个包发送/接收/定时路径对全部历史流扫描 5–6 遍。
   - **方案**：`fin_sent && fin_delivered` 且接收/发送队列空时立即回收已完成流；维护 `ready_tx_stream: [VecDeque<u32>; 3]`、`total_buffered: u64`、`pending_byte_by_class: [u64; 3]`，全操作降至 $O(1)$。
2. **`Block::assemble` $O(M^2)$ 分片扫描与三重数组搬运**（`mpath-core/src/stream.rs`、`session/rx.rs:320-341`）：
   - 每个分片到达从头扫描 `seg_li` 导致 1 MiB 大块耗时 ~28 万次迭代；完成组装后先 `Vec` 再进 `Stream::ready` 再分配 `Vec` 进 `MpSession::ready`。
   - **方案**：无重叠前提下维护 `contiguous_to: u32` / `seg_byte == total` 一步 $O(1)$ 完成判定；直接向 `&mut VecDeque` 移交分片，消除中间 `Stream::ready` 与 `rest` 分配。
3. **ACK/SACK/SNACK 592B 栈拷贝与 $O(W)$ 空扫**（`wire/ack.rs`、`session/rx.rs`、`path/ack.rs`、`path/flight.rs`、`path/recv.rs`）：
   - `AckFrame`（592B `Copy`）按值反复拷贝；`scan_trailing` 与 `dispatch_trailing` 双重解码尾帧；`apply_ack` 对已 SACK 区间逐序号重删；`mark_local_loss_li` 对空洞逐序号递增空扫；`FlightRing::drain_below` 每 32 键重扫 `overflow` 呈 $O(K^2/32)$ 且频繁收缩/重分配 28 KiB；`RecvBitmap`（2048 bit ≈ 3 MB）在高 BDP 下触发 `overflow.remove(0)` 的 $O(N)$ 搬移。
   - **方案**：以轻量切片/索引代替按值拷贝 `AckFrame`；单遍解码全部尾帧；`apply_ack` 与丢包扫描仅访问 `sack_li` 补集区间；`FlightRing` 固定复用容量并直接线性推进 `overflow` 清理；`RecvBitmap` 扩展至高 BDP 分段位图 + `VecDeque` 溢出队列。
4. **`mpath-qio` 假零拷贝与每包线性扫描**：
   - `SlabPage::prepare_for_rx` 每收 1 包对 2048B 缓冲全量 `resize(2048, 0)` 无效清零。
   - 入站 `Data` 先 `extend_from_slice` 进 `rx_arena: BytesMut` 再 `.freeze()`（二次拷贝 + `Bytes` 原子计数）；出站先编码到 `MpSession.scratch` 再 `copy_from` 进 `SlabPage`（二次拷贝）；`apply_cmd_li` 每次无条件 `data.clone()`。
   - **方案**：直接复用 `qio_buf::{BufPool, PooledBuf, LocalBuf}` 替换 `LocalSlabPool`/`SlabPage`（删除 `slab.rs` 261 行，借助 `qio_buf` `u64` 位图与 1 Hz EWMA 自动缩容），单核热路径全用零原子 `LocalBuf`（`Cell<u32>`），`poll_transmit` 直接向 `&mut [u8]` 原地编码。
   - 精简 `LinkAddr`（去掉冗余 `raw: [u8; 64]` 从 88B 缩至 28B），`Core::find_path` 由线性扫描改为 `ihash::HashMap<(u16, SocketAddr), usize>` 或按 `link_idx` 索引直查，合并循环内 4 次 `Instant::now()` 为 1 次。

## 验收标准

- `mpath-core` 稳定态收发/ACK 路径经 `alloc.rs` 断言 **0 次堆分配**，新增 4–8 路径 + 5%/15% 丢包与 1 MiB 大块重组微基准吞吐显著提升。
- 消除全部 `stream_of` 长期滞留与入出站双份 `memcpy`。
