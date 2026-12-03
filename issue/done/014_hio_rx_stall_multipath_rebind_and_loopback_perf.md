# 014 修复 `mpath-hio` 接收通道 50 ms 假死、NAT 重绑定劫持与单入口 7 路径膨胀

状态：Done（已合入 `d3c6255` 及后续驱动/服务端收敛优化，通过单测、环回与公网实测验证）
优先级：P0（已解除对 `010` 广域网基准实测的阻塞）

## 复现现象（环回实测）

在环回 `127.0.0.1` 零丢包环境下对 `target/release/msync` 进行基准诊断，发现严重双峰吞吐坍塌与多路径计数异常：

1. **8 MiB 随机不可压缩文件 × 6 次同参运行（`--ports 1 --compress off`，`loss_retransmits: 0`）**：
   - 第 0、1、2、4 次：`874 ms (76.9 Mbps)`、`862 ms (77.9 Mbps)`、`815 ms (82.4 Mbps)`、`574 ms (117.0 Mbps)`
   - 第 3、5 次：`53 ms (1,267.7 Mbps)`、`43 ms (1,562.5 Mbps)` — **相差 36 倍**
2. **17 MiB 随机不可压缩文件（`--ports 4`）**：
   - 跨 `highspeed`/`balanced`/`smooth` 与 `--compress off` 均跌落至 `1.38–1.84 s`（`78–103 Mbps`），且统计输出 **`CLI: ports_used: 7`**、**`SRV: ports_used: 1`**（而非预期的双向 `4`）。

## 根因定位

1. **Bug 1（`mpath-hio` RX 反压 50 ms 棘轮假死）**：
   - `mpath-core/src/stream.rs:92` (`Block::drain_into_ready`) 对每 ~1.36 KiB UDP 分片产出 1 个 `Chunk`；
   - `mpath-hio/src/shard.rs:41` 中 `SHARD_CHUNK_CAP = 256`（仅约 348 KiB 缓冲）；
   - `mpath-hio/src/driver.rs:485-505` (`deliver_chunk_li`) 在 `chunk_tx.try_send` 返回 `Full` 时暂存 `self.pending_chunk` 并返回；
   - `MpShardHandle::{recv, try_recv}`（`mpath-hio/src/shard.rs:77, 162`）**排空 `chunk_rx` 后从未唤醒 `sig_tx`**；
   - `spawn_task_li`（`mpath-hio/src/driver.rs:1073-1095`）只按 `session.next_timer(now)` 计算休眠截止时间，忽略 `pending_chunk.is_some()`，最坏休眠完整 **`TICK_MAX = 50 ms`**。`348 KiB / 50 ms ≈ 7 MiB/s ≈ 57–80 Mbps`，与实测完全吻合。
2. **Bug 2（`Core::route()` NAT 重绑定错配劫持 `path 0`）**：
   - `mpath-hio/src/driver.rs:305-338` 中当客户端其它端口（如 `C1..C3`，携带 `header.path_slot = 1..3`）发包抵达服务端 `link_idx = 0` 时，`bind_li.get(header.path_slot)` 为 `None`，随后 `.or_else(|| bind_li.iter().enumerate().find(|&(_, entry)| same_ip(entry)))` **直接将同 IP 不同端口的新路径误判为 `path 0` 的 NAT 端口迁移**，覆盖 `path 0` 远端地址，导致服务端永远坍缩为 `ports_used = 1`。
3. **Bug 3（`conn::build()` 单入口 7 路径膨胀）**：
   - `mpath-hio/src/conn.rs:312-326` 当 `role == Role::Client && peer_addr_li.len() == 1 && link_li.len() > 1` 时，预先创建了 `link_li.len()`（4）条全部指向服务端端口 0 的路径；握手收到 `HelloAck` 后，`plan_peer_port_expansion` 又额外新增 `(1, p1)..(3, p3)`，形成 `4 + 3 = 7` 条路径。
4. **Check 4（低 RTT 下 `ack_every_thresh` 与 `cwnd` 交互检查）**：
   - `ACK_EVERY_PKT = 16`、`ACK_DELAY = 4 ms`，检查 Bugs 1–3 修复后 3 种 CC 模式（`highspeed` / `balanced` / `smooth`）在低 RTT 环回是否存在 `cwnd < ack_every_thresh` 导致的延迟 ACK 停顿，必要时做保护性收敛。

## 修改与验收标准

- **`mpath-hio/src/shard.rs`**：提升 `SHARD_CHUNK_CAP` 至 `2048`（`SHARD_CMD_CAP` 至 `256`）；在 `MpShardHandle::{recv, try_recv}` 消费后当 `chunk_rx.len()` 到达高水位释放（`CAP - 1`）、半满（`CAP / 2`）或清空（`0`）时触发 `self.wake()`。
- **`mpath-hio/src/driver.rs` + `mpath-core/src/session/{mod,rx}.rs`**：
  - `spawn_task_li` 在 `pending_chunk.is_some()` 时将 `horizon` 夹紧为 `now + SPIN_FLOOR`；确保 `Core::drive` 每次唤醒均执行 `deliver_chunk_li()`。
  - `Core::route()` 仅在现有路径匹配同 IP + `rcv.peer_slot == Some(header.path_slot)`（以及客户端尚未记录 `peer_slot` 的同索引初始路径）时执行 NAT 端口迁移；服务端遇到新 `path_slot` 时走 `register_path`。
- **`mpath-hio/src/conn.rs`**：当 `role == Role::Client && peer_addr_li.len() == 1 && link_li.len() > 1` 时初始仅绑定 `(0, peer_addr_li[0])`，由 `plan_peer_port_expansion` 整齐展开为 `N` 条 1:1 对角路径。
- **回归测试与性能门禁**：
  - `mpath-hio/tests/hio.rs` 新增反压排空无 50 ms 停顿测试、单入口 4 端口展开（双向 `ports_used == 4`、无 NAT 重绑定劫持）测试，且保留通过 `hio_route_rejects_forged_conv_and_rebinds_nat`。
  - 实测环回 8 MiB × 6 次（`--ports 1` 与 `--ports 4`）与 17 MiB 随机不可压缩传输均稳定 `< 0.20 s`（`> 700 Mbps`），零双峰坍塌，CLI/SRV 均报告 `ports_used: 4`。

## 最终实测与验收结果

- `mpath-hio` 回归与全工作区测试（`./test.sh`）：`216 passed, 2 skipped`，`./sh/clippy.sh` 零警告。
- 最新 Release 环回实测（8 MiB 随机不可压缩，`--ports 4 --compress off`）：客户端 `elapsed_ms=15`（`4478.846 Mbps`，`loss_retransmits=0`）、服务端 `loss_retransmits=0`，双端 `ports_used=4`，`cmp` 与 `sha256sum` 一致。
- 跨 7 组真实公网链路基准（`msync/bench/result.json`）均稳定报告 `ports_used=4`。
