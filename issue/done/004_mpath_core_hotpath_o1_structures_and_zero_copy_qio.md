# 004 `mpath-core`/`mpath-qio` 热路径 $O(1)$ 数据结构与零拷贝 `qio_buf` 重构

状态：Done
前置依赖：`003`

## 完成内容与架构演进

1. **`LinkAddr` 结构体与线缆瘦身（`mpath-link/src/addr.rs`）**：
   - 删除冗余 `raw_len` 与 `raw: [u8; 64]`，将 `ADDR_WIRE_LEN` 从 `88 B` 压缩至 `23 B`（`1 + 2 + 16 + 4`），结构体降为 `24 B`。
2. **`MpSession` $O(1)$ 流调度、零拷贝重组与回收闭环（`mpath-core/src/{stream.rs, session/{mod,stream,stats,rx,tx_data}.rs}`）**：
   - **完整流生命周期回收**：新增 `try_reclaim_stream` 与 `closed_rx_una`/`closed_rx_ooo`，在 `fin_sent && fin_delivered` 且接收/发送队列排空后立即回收 `stream_of` 条目并拦截迟到重复数据帧；无序流通过 `seq_ahead(delivered_una, fin_seq)` 严格推进，修复半空间边界、零长度错误分片与本地流防重放边界。
   - **全路径 $O(1)$ 状态查询**：新增 `ready_tx_stream: [VecDeque<u32>; 3]`、`pending_tx_byte_by_class: [u64; 3]`、`total_tx_queued_byte`、`total_rx_buffered`，淘汰热路径全表扫描。
   - **零拷贝直投重组**：移除中间 `Stream::ready` 与逐片拼装分配，单包有序/无序块走零 HashMap 直投快路径，多片乱序块通过 `Block::covered_to` $O(1)$ 连续判定 + `Block::drain_into_ready` + `Stream::spare_seg` 复用分段向量容量，彻底消除稳态堆分配。
3. **ACK/SACK/SNACK、`FlightRing` 与 `RecvBitmap` 热路径优化（`mpath-core/src/{wire/ack.rs, session/{rx.rs,rx_seq.rs,tx.rs,tx_data.rs}, path/{ack.rs,flight.rs,recv.rs}}`）**：
   - `AckFrame::reset` / `AckFrame::decode_into` 原地解码复用，`build_ack_into` 复用调用方 `AckFrame` 槽位；`validate_trailing` + `dispatch_trailing` 避免空尾帧初始化 592 B `AckFrame` 与单 ACK 二次解码。
   - `FlightRing::drain_below` 改为按引用回调并单遍 `overflow.retain` 清理，移除会话中空环缩容重分配；`LinkPath::apply_ack` 与 `scan_loss_gap` 按 `ring_bounds_if_no_overflow` 与 `OVERFLOW_SCAN_MAX` 夹紧并只扫描 SACK 补集空洞。
   - `RecvBitmap` 扩展至 `WORDS = 64`（4096 位窗口）并将 `overflow` 切换为 `VecDeque` + `partition_point`。
4. **直接零拷贝 `TxSink` 与 `qio::buf::BufPool` 融合（`mpath-core`、`mpath-qio/src/{slab.rs,driver.rs,conn.rs,punch.rs}`）**：
   - 新增并导出 `pub trait TxSink` 与 `MpSession::poll_transmit_into`（保留 `poll_transmit` 兼容接口）。
   - `SlabPage` 直接透明封装 `qio::buf::PooledBuf`，`LocalSlabPool` 直接复用 `qio::buf::BufPool`（`SizeClass::K2` + `trim_idle_rss` 自动归还空闲物理页，Linux 零 `memset` 且非 Linux/Miri 安全的 `as_uninit` 先写后 `set_len`）。
   - `mpath-qio` 驱动使用 `SlabTxSink` 直接编码入 `SlabPage`、使用 `queue_send_or_return` 消除 `Bytes::clone`、使用 `path_map: RefCell<HashMap<(usize, LinkAddr), usize>>` $O(1)$ 查路、`RX_ARENA_CAP = 256 KiB` 并复用单轮 `Instant::now()`。

## 验收与实测数据

- **全量构建与静态门禁**：`./sh/clippy.sh` 0 警告，禁用符号（`Arc`/`Mutex`/`RwLock`/`OnceLock`/`Atomic*`/std `HashMap`/`HashSet`/`#[allow]`/`#[expect]`）0 命中，`./test.sh` **165/165 全部通过**（`mpath-core::alloc` 验证稳态收发/ACK/SACK **0 次堆分配**，500 条短期有序/无序流 100% 回收并拦截迟到包）。
- **Criterion 微基准实测**：
  - `wire/data_header_encode_decode`：`60.6 ns`（`19.97 GiB/s`）
  - `session/tx_rx_loopback_1k_pkts`：`1.63 ms`（`611.7 Kelem/s`）
  - `session_4path_loss/tx_rx_4path_5pct_loss_sack`：`889.2 µs`（`1.36 GiB/s`，4 路径 5% 丢包 SACK/SNACK 恢复）
  - `reassemble/reassemble_1mib_block_ooo`：`127.3 µs`（`7.67 GiB/s`，1 MiB 四路交错乱序分片重组）
