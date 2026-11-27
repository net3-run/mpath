# 012 参考竞品 MPQUIC 架构的系统级传输优化

状态：Done（`207 passed, 2 skipped`, clippy `-D warnings -W clippy::absolute_paths` 零告警）
参考工程：`../tquic`, `../xquic`, `../picoquic`, `../noq`, `../gm-quic`

## 已解决问题与落地改动

1. **消除 `min_active_mtu()` 木桶锁定（`mpath-core`）**：
   - 删除 `MpSession::min_active_mtu()`，新增 `path_payload_budget(path_id)`，先 `best_path` 选路再按单路 `min(path.mtu, peer_mtu)` 预算载荷；`flush_rtx` 最多前窥 8 条并以 `split_job` 按跳过路径的较小 MTU 或全盘上限拆片（新增回归测试 `heterogeneous_mtu_avoids_min_active_cap_and_splits_rtx` 实测 path 1 发送 `>1280 B` 并跨 1200-MTU path 0 拆片恢复）。
2. **`Standby` / `Draining` / `Closed` 路径状态与失败快速排空**：
   - `PathState` 扩展为 `{ Probe, Active, Standby, Draining, Closed }`（含 `is_live()`），TCP（`RELIABLE_STREAM`）默认激活至 `Standby`，仅在无健康 `Active` 路径时启用；新增 `MpSession::drain_path`（空载时收敛至 `Closed`）与 `MpSession::on_path_lost` 保留 `path_li` 索引并在位将非握手在途包回迁 `rtx_li`（`tcp_standby_isolation_and_failover` 验证）。
3. **调度器、尾克隆与截止时间重注入（Deadline Reinjection）**：
   - `best_path` 引入 `is_stale` 过滤（`pto_backoff > 0 || elapsed >= 2 * effective_pto`）与动态 `2 * fast_BDP` 钳制（256 KiB..=2 MiB）BLEST HoL 上限，并在有序流阻塞时绕行发送无序流；`reinject_path` 统一以 4 档表（`Active`/`Standby` x `InWindow`/`Escape`）按 `eta_us` 最优并旋转平局；`emit_tail_clone` 禁止 `try_cnt > 0` 级联克隆、消耗 alt 预算并约束 `alt.state == Active && alt_srtt <= 2 * home_srtt`；新增不罚拥塞窗口的非对称慢路 `collect_deadline_reinject`，`PTO_COLLECT_PER_PATH` 提至 32。
4. **跨路径纯 ACK、PTO 指数退避、伪丢包回退、PMTUD 根因修复与 ECN CE**：
   - `flush_ack_li` 对 `Standby`、严重丢包或非对称慢反路启用 `best_ack_path` 跨路径返回（1/4 采样保留同路 RTT 测量）；`ack_every_thresh` 在高在途或高速下自适应扩倍（上限 16）。
   - `LinkPath::effective_pto` 按 `pto_backoff`（上限 `4x / 3s`）指数退避并在 `>=4` 触发超时、在地板 MTU 持续失联转回 `Probe` 重探/淘汰；`lost_ring` 32 槽位检测乱序伪丢包并通过 `CoreState::refund_spurious_loss` 退还丢包字节且不重复扣减 `inflight`。
   - 修复 `PmtudState::poll_blackhole` `hi = u16::MAX` 与 `settle` 每次轮询重置 `recheck_at` 的根因，接入 `ack.rs` 全包长确认及 SACK 满包黑洞感知。
   - `CoreState::bucket_cap()` 低速按 `<150 KB/s` 分档（2x / 4x MSS_BYTE）；打通 `mpath-qio` RX `ECN CE (0x03)` -> `MpSession::on_ecn_ce` -> `Congestion::on_ecn_ce`（0.85x 退让 + 1-RTT 冷却，单元测试覆盖）。
5. **安全建路准入、3 倍防放大、NAT Rebinding 原地迁移与 `ObservedAddr`**：
   - `Header::decode_slice` 在 `mpath-qio` `Core::route` 分配路径前校验 16B 包头与 `conv_id`（`qio_route_rejects_forged_conv_and_rebinds_nat` 验证拒绝伪造包且同 IP 改端口原地迁移 `path_cnt == 1`）；服务端对未验证路径执行 3x `rx_unverified` 防放大限制（`server_anti_amplification_and_observed_addr` 验证）；新增 `PacketKind::ObservedAddr` / `Frame::ObservedAddr(LinkAddr)`（`wire_frames_roundtrip` 验证）。
