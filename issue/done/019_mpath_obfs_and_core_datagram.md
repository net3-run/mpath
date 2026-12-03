# Issue 019: `mpath-obfs` 零加密 `ihash` 混淆层与 `mpath-core` 低延迟 Datagram/漫游扩展

状态：Todo
优先级：P0

## 对标方案与设计

参考 `../mosh/src/crypto/`（AES-128-OCB3 帧头加密与单向防重放序列号），本项目不走加密，采用 `ihash 0.2.3` 实现跨平台（x86_64 AES-NI / aarch64 AES+NEON）零加密高速混淆与 O(1) 多会话解复用：

1. **新 crate `mpath-obfs`**（仅依赖 `ihash`、`mpath-link`、`bytes`、`thiserror`，无环依赖）：
   - 由 16 字节 `UUID` 派生每会话静态参数：
     - `sid: u64 = ihash::seed::hash64(&uuid, DOMAIN_SID)`
     - `tag_seed: u64 = ihash::seed::hash64(&uuid, DOMAIN_TAG)`
     - `nonce_salt: u64 = ihash::seed::hash64(&uuid, DOMAIN_SALT)`
   - 固定 20 字节包头 `OBFS_HDR_LEN = 20`（保持等长开销，完整兼容 `UDP_GRO`/`UDP_SEGMENT` GSO）：
     - `[0..8]   wire_sid: u64 = sid ^ ihash::seed::hash64(&nonce.to_le_bytes(), DOMAIN_MASK)`
     - `[8..16]  nonce: u64 = (dir_bit << 63) | ((pkt_ctr ^ nonce_salt) & !(1u64 << 63))`
     - `[16..20] tag: u32 = ihash::seed::hash32(ciphertext_payload, tag_seed ^ nonce)`
     - `[20..]   payload ^= ihash::seed::stream(&uuid, nonce)`（原地 SIMD XOR）
   - `peek_session_id(pkt)` 仅需 1 次 `hash64`（~2 ns）即可在共享端口上 O(1) 定位目标会话，先验 `tag` 再原地解混淆。
   - 提供 `ObfsLink<L, B>` 包装任意 `AsyncLink<B>`，从 `meta().mtu` 扣除 `OBFS_HDR_LEN`，支持单包、批量 `try_send_mmsg`/`try_recv_mmsg` 与 `try_send_gso_vectored`。

2. **`mpath-core` 低延迟无队头阻塞 Datagram 与零空闲关闭**：
   - 新增 `PacketKind::Datagram = 12`：携带 `pkt_seq` 与 `ts_us`，参与接收端 `AckFrame` 确认以驱动多路径 RTT、丢包估计与 ECF 最快路径调度，但不进入 `FlightRing` 重传队列（利用 `SentPacket::flags` 新增 `PKT_UNRELIABLE` 位，维持 `SentPacket <= 104` / `SentBody <= 64` 编译期断言）。
   - `MpSession::queue_datagram(data: Bytes)`（有界队列 64 条，满时淘汰最旧未发状态包）与 `MpSession::poll_datagram() -> Option<Bytes>`；`tx::flush_datagram` 置于 `flush_ack_li` 之后、`flush_data` 之前。
   - `MpConfig::idle_timeout == Duration::ZERO` 时禁用传输层自动超时断链（由上层会话管理器按心跳与 `--timeout` 控制），并暴露 `MpSession::last_recv_at(&self) -> Instant` 与 `MpSession::update_path_remote`。

## 正确性测试要求

- `mpath-obfs/tests/obfs.rs`：往返还原、单比特篡改/截断/错 UUID 拒绝、`wire_sid` 每包随机化验证、1000 会话 `peek_session_id` O(1) 路由测试、`ObfsLink` 收发测试。
- `mpath-core/tests/suite/datagram.rs`：Datagram 丢包不阻塞后续包、正常触发 ACK 与 RTT 采样、队列满淘汰最旧包、`idle_timeout = ZERO` 永不自动关闭。

## 性能基准设计

- `mpath-obfs/benches/obfs_hotpath.rs`（`harness = false`）：同机对比 `mpath-obfs` (`ihash`) 与 `aes-gcm`（dev-dependency）在 64B / 512B / 1400B 载荷下的吞吐（GB/s）与每包延迟（ns）。

## 验收标准

- `./sh/clippy.sh` 零警告、`./test.sh` 全量通过。
- `mpath-core` `core_hotpath` 基准无退化，`mpath-obfs` 1400B 载荷显著快于 AEAD 基准。
