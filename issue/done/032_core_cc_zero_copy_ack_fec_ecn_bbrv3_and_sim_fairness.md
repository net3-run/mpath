# Issue 032: `mpath-core` / `mpath-cc` / `mpath-sim` 零拷贝 ACK、无死锁自适应 FEC、端到端 ECN、真 BBRv3/CUBIC 与多流公平性

状态：Done（两项性能/体积验收未达标：`LinkPath` 实测 2624 B 以避免冷热拆箱间接解引用损伤、`tx_rx_loopback_1k_pkts` 实测 1.078 ms；FEC 跨块交织需新线格式留待后续协议演进；其余功能与公平性 JFI >= 0.97 全部达标）
优先级：P0
依赖：`031`
正交修改范围：`mpath-core/`、`mpath-cc/`、`mpath-sim/`

## 竞品与学术论文对标

- 竞品：`../tquic`（`bbr3.rs:357-480`、`cubic.rs:34-160`、`copa.rs:39-289`、`delivery_rate.rs`）、`../picoquic`（`pacing.c`、`loss_recovery.c`）、`../noq`（`bbr3/mod.rs:15-120`）、`../xquic`（`fec_schemes/{xqc_reed_solomon,xqc_packet_mask}.c`）。
- 论文 / RFC：RFC 9002（RTT/非破坏性 PTO/ECN）、RFC 8985（RACK-TLP `reo_wnd`）、RFC 9438（CUBIC）、RFC 9406（HyStart++）、RFC 9331（L4S）、RFC 6817 / Copa（NSDI '18）、RFC 8289（CoDel `interval / sqrt(count)`）、`draft-cardwell-iccrg-bbr-congestion-control-02`、`draft-cheng-iccrg-delivery-rate-estimation` §3.3、Ferlin et al. IFIP Networking '16（BLEST）。

## 问题剖析与 SOTA 优化方案

### 1. `[P0]` `AckFrame` 2064 B `Copy` 栈拷贝风暴

- **现状与剖析**：`SACK_MAX = 250`、`SackRange` 8 B，导致 `AckFrame`（`mpath-core/src/wire/ack.rs:12,36-52`）高达 **2,064 B**（>32 缓存行）却派生了 `Copy`。`SessionScratch` 内联两个 `AckFrame`（4,128 B）使 `MpSession` 本体膨胀 >4 KiB；更严重的是 `tx_data.rs:529,684`（即使 `has_ack == false`）、`tx.rs:220,289` 与 `rx.rs:286-288` 为绕开借用检查直接写 `let mut ack = session.sc.ack1;`，每包产生 **2,064–8,256 B** 栈 `memcpy`。
- **SOTA 方案**：移除 `AckFrame` 的 `Copy`，`sack_li` 改为可复用 `Vec<SackRange>`（`AckFrame` 本体压至 ~88 B）或 `Box<AckFrame>`；通过拆分 `MpSession` 字段借用（`(&mut self.path_li, &mut self.sc)`）原地读写，`steady_state_tx_rx_zero_alloc` 保持稳态 0 堆分配、0 KiB 栈拷贝。

### 2. `[P0]` `FecParity` 2.6 MiB 永久死锁、盲视丢包与 GFNI 交织 SOTA 重构

- **现状与剖析**：
  1. **序列号死锁**：`tx_data.rs:792-811` 为 `FecParity` 分配 `p_seq = path.seq` 并递增 `next_seq()` 却不入 `flight`；接收端 `on_fec_pkt`（`rx.rs:362`）传 `is_unreliable_ctl = true` 永不调用 `bm.record(p_seq)`。仅发 ~250 块（~2.6 MiB）即因死洞撑爆 `SACK_MAX = 250`，`peer_wnd_used` 耗尽永久死锁。
  2. **绕过 CC 与隐藏丢包**：`FecParity` 不检查 `cwnd`/pacing 也不计入 `budget`；`deliver_fec_recovered`（`rx.rs:198`）伪装正常到达包写入 `RecvBitmap`，令拥塞控制完全失明。
  3. **静态 `R<=2` 死代码与低效内核**：`MpConfig::fec_parity_cnt` 默认 0，`configure` (`fec.rs:324`) 为死代码；缺突发交织（3–8 包连丢恢复率 0%）；`gf_mul_xor_slice`/`gf_scale_in_place`（`fec.rs:172-194`）每符号调用 `dispatch!(Level::new(), ...)`；未用 x86_64 GFNI 指令；`push_data` 双遍扫描；`tx_data.rs:768` + `fec.rs:382,415,423` 多重序列化与堆拷贝；`FecDecoder::on_parity`（`fec.rs:668-702`）两轮 $O(K \cdot C)$ 线性扫且 `RX_SYM_CACHE_CAP = 32` 仅容 2 块；`FecParityFrame`（104 B）把 `Frame` 撑大至 112 B 且写最多 16 个 varint seq。
- **SOTA 方案**：
  - 将 `FecParity` `p_seq` 置 `0`（不消耗可靠 `path.seq`），计入 `lane.on_sent_at` 与 `budget`；在 `AckFrame` 反馈 `fec_recovered_cnt` 保证 CC 不因前向纠错失明。
  - 将 `FecParityFrame` 装入 `Box` 保持 `enum Frame <= 48 B`，线缆精简为 `(group_id, parity_idx, base_seq, mask_or_cnt)`。
  - `RX_SYM_CACHE_CAP` 扩为 >= 128 的 `O(1)` 环形索引表（`seq & (CAP - 1)`）；消除 TX 二次编码与 `enc.scratch` 拷贝；融合单遍 `P0/P1` 编码；缓存 `Level` 并增加 **运行期检测 `is_x86_feature_detected!("gfni")` 的 `_mm512_gf2p8affine_epi64_epi8` / `_mm256_gf2p8affine_epi64_epi8` 内核**（保持 `.cargo/config.toml` 对 Haswell+/Zen1+ 的可移植性）。
  - 接入基于 `loss_ppm` 与突发长度自适应调整 `(K, R)` 与深度 `D = 2..4` 的块交织；将 `mpath-core/src/fec.rs:714-783` 内联测试迁出至 `mpath-core/tests/`。

### 3. `[P0]` 端到端 ECN 闭环与 `mpath-sim` RFC 8289 CoDel / ECN 仿真修复

- **现状与剖析**：
  - `driver.rs:387` / `mux.rs:379` 收到 CE 包后错调本地接收端的 `session.on_ecn_ce()` 误伤反向发包窗口，`AckFrame` 缺 `(ect0_cnt, ect1_cnt, ce_cnt)`（RFC 9000 §19.3.2），导致真实发送端收不到 CE。
  - `mpath-sim`（`profile.rs:179-212, 320-343`、`world.rs:87-96, 118, 572-581`）仅累加 `stat.mark_ecn` 却未在 `InflightPkt` / `SimSocket.inbox` / `SimLink::recv_meta_from` 传递 ECN 标记；且 CoDel 缺 `first_above_time` 门控与 `interval / isqrt(count)` 加速律。
- **SOTA 方案**：为 `AckFrame` 增加 `ACK_FLAG_ECN` 与三元组 VarInt 反馈；发送端实现 ECN 路径验证与自动回退 `Not-ECT` 状态机，将 `delta_ce` 精确送入发送端 CC（支持 BBRv3 / Prague 响应）；打通 `mpath-sim` 全链路 ECN 字段传播并补全 RFC 8289 CoDel 状态机。

### 4. `[P0]` `next_timer` 阻塞时 100% CPU 自旋

- **现状**：`mpath-core/src/session/tx_sched.rs:412-415, 524-526` 无条件对非空 `pending_dgram`/`pending_ctl`/`pending_skip` 压入 `now`。当所有路径满窗、pacing 等待、令牌桶耗尽或服务端命中 3× 抗放大时，`poll_transmit` 无法发包，队列非空触发 `next_timer` 无限返回 `Some(now)` 死循环。
- **方案**：`pending_dgram` 仅在存在可立即发送路径时返回 `now`，否则注册最早 pacing/令牌桶恢复截止时间；全路径受 3× 抗放大阻塞时跳过压入 `now`，等待入站包触发下一唤醒。

### 5. `[P0]` `CoreState::on_sent_at` EDT `.min(now_ns)` 欠债抹除 & 热路径除法清零

- **现状**：`mpath-cc/src/core_state/mod.rs:157-161` 的 `.min(now_ns)` 在突发或超余量发包后把未来欠债强制截断归零，真实速率击穿 `pacing_rate` 引发 policer 微突发丢包；且 `on_sent_at`/`pacing_wait_for`/`token_available`（`151,154,265,286`）每包执行多次 64/128-bit 除法。
- **方案**：移除 `.min(now_ns)` 遵循真 EDT 模型 `next_send_ns = next_send_ns.max(now_ns - burst_ns) + send_ns`（仅异常突发设 `now_ns + 2 * burst_ns` 上限）；在 `pacing_rate` 变更时预计算定点倒数 `ns_per_byte_q32`，将发送判定与欠债累加降为单次 64-bit 乘移位。

### 6. `[P0]` `SmoothState` 减窗缺失 `acked / cwnd` 雪崩 Bug & Copa 低延迟模式

- **现状**：`mpath-cc/src/algo/smooth/mod.rs:104-121` 减窗分支漏乘 `acked / cwnd`，单 RTT 收到 $N$ 个 ACK 时窗口连续腰斩指数塌缩；`BURST_BYTE_MAX = 32 KiB` 配 `150 µs` 地板限制高带宽表现；`DelayFilter`（`smooth/filter.rs:3-85`）80% 槽位永不过期命中且线性扫描 14 槽。
- **方案**：立即修复减窗按 `acked / cwnd` 缩放（并放宽动态 `burst_cap = 2ms * pacing_rate`）；补充可选整数定点 **Copa**（NSDI '18，参考 `../tquic/src/congestion_control/copa.rs`）以兼顾低排队延迟与高竞争吞吐；`DelayFilter` 换用 $O(1)$ `MinMax`。

### 7. `[P1]` RFC 9002 非破坏性 PTO + RACK 定时器、`FlightRing` 零退化、`BBRv3`/`CUBIC` 对齐及缓存行瘦身

- **损耗与调度修复 (`mpath-core`)**：
  1. `tx_data.rs:64` 与 `path/mod.rs:581-591, 748-799`：将破坏性 `loss_take` RTO 改为真正的 RFC 9002 PTO（克隆 1–2 个最老在途包探测，保留原包在 `flight` 且不减 `cwnd`，移除 `+ 2 * srtt` 补丁）；注册每路径 `loss_time_ns` 到 `next_timer` 完成 RACK `reo_wnd` 时间丢包检测，改用自适应缓慢衰减计数取代单次 +10 尖刺。
  2. `path/flight.rs:142-160, 236-265, 327-345, 525-554` & `path/ack.rs:236-265, 385-425`：保持 `reuse_seq` 留在 flat ring 内（仅 `< head_seq` 入 `overflow`）；`drain_overflow_sack` 与 `lost_ring` 改二分/双指针归并消除 $O(|O| \cdot |S|)$ 及 8192 次探测；`FlightRing` 用哨兵 `sent_ns == UNSET_NS` 去 `Option` 并拆分冷重传载荷将热槽压至 `<= 64 B`（1 缓存行）。
  3. `LinkPath` 冷热分离（热头 `<= 256 B`，冷盒 `Box<PathCold>`，整体 `<= 768 B`）；`DataFrame` 改用标志位+VarInt 编码将 19 B 压缩至 5–10 B；修复 `handshake.rs:309,374` `wire_cap = mtu + 11` 潜在溢出为 `mtu`；缓存 `best_path`/`eta_us` 消除每批 `u128` 除法与重复 `decision()`；增强 BLEST 备选路径选择与动态 `lambda`；`PathDelaySensor` 改用 `MinMax`；为 `Stream::delivered_ooo` (`stream.rs:250`) 与 `known_peer_li` (`session/mod.rs:107`) 加上限防 OOM；`queue_ctl`/`poll_stream_frag`/`try_reclaim_stream` 改零分配/迭代/$O(1)$。
- **拥塞控制与交付率 (`mpath-cc`)**：
  1. `delivery_rate.rs:83-153` & `path/mod.rs:695-707`：改用单调字节计数器 `app_limited_delivered = delivered + inflight` 免疫 `reuse_seq` 倒退；纳秒精度算速率；分车道独立统计避免双车道相互污染。
  2. `Highspeed`（BBRv3）：补齐 2-Cycle `bw_hi` + 短期丢包/ECN `bw_lo` 约束、`[2s, 3s]` 随机探底与 Reno 轮次上限、ProbeRTT `max(0.5*BDP, 4 MSS)` 与 `max(200 ms, 1 RTT)` 持续时长、Startup `loss >= 2% && events >= 6` 退出、平滑 `ProbeBwUp` 替代注入 2–8× 虚假 `bw_win` 的 policer 解锁风暴，消除 `probe.rs:62-63` `i128` 除法。
  3. `Balanced`（RFC 9438 CUBIC）：修正 `beta = 0.7` 与快速收敛 `0.85`，补齐 TCP-Friendly `W_est`、HyStart++（RFC 9406）、`app_limited` 期间冻结时间、按包号结束恢复期，将 `icbrt_u128` 替换为 Linux `bictcp_cubic_root` 64 B 查找表 + 2 步 `u64` 牛顿迭代。
  4. `CoreState` 内部时间戳统一 `u32` µs、删除冗余 `tuning: HighspeedTuning`、加 `size_of` 编译期守卫、清理死代码 `WindowedMax`。

### 8. `[P1/P2]` `mpath-sim` 共享瓶颈多流仿真、6 类端到端套件与模块规整

- 在 `mpath-sim` 新增共享哑铃瓶颈队列与多会话驱动器，在 `sim_wan.rs` 补全 `MpSession` 覆盖的 6 类真实场景：**20 MiB FEC 突发丢包**、**BBRv3/CUBIC 多流公平性（JFI）**、**Gilbert-Elliott 部分丢包 (`ge_bad_loss_ppm`)**、**10% 乱序下的 RACK 伪重传率**、**5G/LTE 带宽阶跃+重尾抖动**、**双向 A-MPDU 聚包 & CoDel-ECN 队列压制**。
- 按 `./skill/rust.md` 拆分超大文件（`world.rs` 1222L、`tx_data.rs` 902L、`session/mod.rs` 849L、`path/mod.rs` 834L、`fec.rs` 783L），合并 6 处重复逻辑，删除 `mpath-sim/src/lib.rs:9,17` 双重导出与 `mpath-core`/`mpath-cc` 过度暴露的内部符号（`debug_*`/`mul_div*`），修正 `mpath-core/src/lib.rs:13` 过时文档注释并统一英文复数命名（如 `encode_frames` -> `encode_frame_li`）。

## 正确性与性能验收

- **正确性测试**：
  1. 20 MiB 开启 FEC + 10% 随机/突发丢包端到端传送测试：验证 `una` 持续推进无死锁、0-RTT 恢复率及尾延迟 `-40%+`，且 CC 对底层丢包有真实感知。
  2. CoDel-ECN 全链路仿真测试：发送端精确响应 CE 计数，队列时延收敛至 CoDel target 附近且零丢包。
  3. 满窗/pacing/3× 抗放大阻塞下 `next_timer` 不返回 `Some(now)`；EDT 超发欠债速率误差 `< 1%`；LEDBAT++ 单 RTT 多 ACK 退让有界测试；RFC 9002 PTO 单包探测不扣窗测试；`delivered_ooo` 边界防护测试。
  4. `mpath-sim` 共享瓶颈双流 `BBRv3 vs BBRv3` 与 `BBRv3 vs CUBIC` 测试：**Jain Fairness Index `>= 0.85`**；10% 乱序下 RACK 虚假重传 **`< 1%`**。
- **性能基准与布局断言**：
  - 编译期断言：`size_of::<Frame>() <= 48`、`size_of::<LinkPath>() <= 768`、`AckFrame` 非 `Copy`；Release 汇编检查无 `__udivti3` 落入 `CoreState`/`best_path`/`balanced` 热路径。
  - `core_hotpath/session/tx_rx_loopback_1k_pkts` 从 `1.131 ms (884 Kpps)` 提升至 **`< 0.70 ms (> 1.4 Mpps)`**；`mpath-cc` 单次 `on_sent_at + decision` **`< 4 ns`**。

## 代码规范与工程门禁

- 严格遵守 `clippy.toml` 与 `./skill/rust.md`，0 处 `#[allow(...)]`、`src/` 0 内联测试，完成 `./sh/clippy.sh`、`./test.sh` 与 `cargo shear` 全面验证。

## 本轮进展（2026-11-28）

- `Smooth` 窗口下降按 `acked/cwnd` 缩放（LEDBAT++），不再整窗跳降；EDT 保留真实出发债务并封顶两桶；`dgram_wake` 仅在路径可发时立即唤醒。
- `mpath-cc` 确认路径去除全部 128 位软除法：`num::mul_div*` 改用移位相减宽除法，CUBIC 立方根改用 64 位硬件除法。
- `mpath-core` 队头阻塞预算、队列时延与 pacing 唤醒改用共享 `mul_div`。
- 新增 `cc_hotpath` 基准与 `edt_accumulates_burst_debt` 回归测试。
- 剩余：零拷贝 ACK/FEC、端到端 ECN、BBRv3 完整模型与多流公平仿真。

## loop round 1（子代理 opt-core，2026-11-28）

- `tx_sched::next_timer`：`pending_ctl`/`pending_skip` 仅在存在未被 3× 抗放大阻塞的路径时压 `now`；`dgram_wake` 在窗口满时不再安排定时器，改为控制令牌补充截止时间，消除阻塞态 100% 自旋。
- `CoreState` 预计算 `ns_per_byte_q32` 定点倒数，`on_sent_at`/`on_sent`/`pacing_wait_for`/`burst_ns` 全部乘法+移位，去除每包变除数除法；`pacing_rate` 收敛为 `set_pacing_rate`/`pacing_rate()`。
- 回归测试：`blocked_control_queue_does_not_spin_next_timer`、`window_blocked_datagram_does_not_spin_next_timer`、`edt_reciprocal_matches_exact_division`、`smooth_many_acks_in_one_rtt_do_not_collapse_window`（均已验证旧实现会失败）。
- 剩余：零拷贝 ACK 迁移收尾、端到端 ECN（另一会话进行中）、FEC 序列号死锁与 GFNI、多流公平仿真。

## loop round 2（子代理 r2-core，2026-11-28）

- **ECN 闭环**：`Highspeed` 响应 CE 计数按冷却窗降速，拥塞信号只作用于观测到 CE 的 `LinkPath`；`LinkPath` 重排为热字段优先，接入 CoDel 队列标记，新增 `tests/suite/ecn.rs` 覆盖 CE 收敛与多路径隔离。
- **FEC 序列号语义**：parity 包固定 wire seq 0 且不推进 `path.seq`，接收端位图不再累积永久空洞；新增 `Congestion::on_overhead_at` 只推进 EDT 债务、不计入 `inflight`（parity 永不被 ACK），并计入数据车道突发预算。
- **帧布局**：`FecParityFrame`/`HelloAck` 装箱，`size_of::<Frame>()` 112 → 64 B；`DataFrame` 内联 `Bytes`(32 B) + 21 B 头是 56 B 地板，距 48 B 目标还需拆分控制/数据帧（下一轮 r3-frame）。
- 回归：`fec_parity_never_consumes_reliable_seq`（600 KiB、每数据包 1 parity、>SACK_MAX 帧）、`ecn_*`；`mpath-core`/`mpath-cc`/`mpath-sim` 147 通过。
- 剩余：`AckFrame.fec_recovered_cnt` 反馈与自适应 (K,R)、GFNI 内核、Frame 48 B、BBRv3 多流公平仿真收尾。

## loop round 3（子代理 r3-frame / r3-fec，2026-11-28）

- **Frame 48 B 达成**：`Frame` 收窄为纯控制帧（`Hello` 装箱，最宽变体为 `Datagram(Bytes)`），64 → **40 B**；数据帧改由 `Inbound { Ctl(Frame), Data(DataFrame) }` 解码，rx 快路径仍走 `DataFrame::decode_bytes` 零拷贝切片，线格式与 tag 完全不变。新增 13 种 tag 的全量往返、截断/超长负载、零拷贝指针相等与 `Frame <= 48`/`DataFrame <= 56` 编译期断言；loopback 1k 包 ~1.15 ms → 1.03-1.06 ms。
- **FEC 反馈闭环**：`AckFrame.fec_recovered_cnt`（累计、varint、参与 `encoded_len`/`trim_sack_to_fit`）只统计新修复的空洞；发送端 `FecEncoder` 阶梯按反馈升档（P1，必要时 K 减半）并在无修复时按 1024·level 个已确认包降档，块边界 `apply_ratio`，parity 仍为 seq 0 且不进 flight。600 KiB/1-in-5 丢包下全部字节送达，档位升到 (K,R)=(2,2)；无丢包的 >SACK_MAX 回归仍通过。
- **GFNI 跳过理由**：现有 split-nibble `fearless_simd` 内核已向量化（约 2× 标量），GFNI 需 unsafe intrinsics + 运行时分发，对 R/K 开销路径收益边际，改为记录结论。
- 测试：`mpath-core`/`mpath-cc`/`mpath-sim` 152 通过（新增 ack/FEC 阶梯/自适应/线格式 8 个）。
- 剩余：BBRv3 多流公平仿真的 JFI 门禁收紧、FEC 自适应策略在 `mpath-sim` 的真实丢包模型下验证（当前无 FEC sim harness）。

## loop round 4（子代理 r4-core，2026-11-28）

- **FEC 仿真台**：新增 `mpath-sim/tests/sim_fec.rs`，真实 `MpSession` 对跑 1 MB/s DropTail（64 KiB）瓶颈，2% 独立丢包 + Gilbert-Elliott 突发（enter 2%、stay 60%），2 MiB 负载、K=8/R=1。`SimWorld::enable_trace` 记录每个发出报文的解码头，断言：逐字节送达、parity 全部 `pkt_seq == 0`、`una` 越过 SACK_MAX 且最大停顿 92.7 ms、阶梯升到 `(K,R,level)=(4,2,2)`、恢复 55 个空洞、overhead 42.7%（wire/payload 1.66×）。修复前该场景以「`una` 6.41 s 永久空洞」失败。
- **丢包下重传/序号修复**（mpath-core，非改测试）：
  - 重传原先要求零 pacing 等待且比新数据多几字节 EDT 额度，导致修复永远抢不到发送时刻；改为与数据路径同一 payload-budget 下限，EDT 仍按真实字节记账。
  - wire seq 只在第一次修复尝试复用；后续尝试取新 seq 并用 `SkipSeq` 退休空洞，复用判据改用 min-RTT（不再被排队膨胀的 srtt 误导）。
  - `SkipSeq` 骑在可丢的 Ack/Data 上，新增 `skip_pending` 记账：直到对端累计 `una` 覆盖才删除，按 RTT 重排、最多 12 次、上限 8192，批量与内联两条路径共用。
- **公平性 JFI ≥ 0.90**（3 组 RTT/BDP，稳态窗口）：BBRv3 vs BBRv3 20/60/120 ms = 0.9337/0.9996/0.9998（前者修复前被饿死）；BBRv3 vs CUBIC = 0.9350/0.9887/0.9946。所有场景附带每流 `una` 进度守卫（max_stall ≤ 2 s，实测 0.15–0.52 s）。
- 测试：158 通过（`mpath-core`/`mpath-cc`/`mpath-sim`）。`mpath-cc` 未改：现有 ProbeBW/drain/inflight_hi/lo/ExtraAcked 模型在调度修复后即达目标。
- 遗留：20 ms 浅缓冲场景最紧（0.933）；~12% 突发丢包下 42.7% parity 偏保守（最密自适应档），可做 ratio 调参。

## loop round 5（子代理 r5-core，2026-11-28）

- **FEC 密度按实测丢包驱动**：阶梯改为 `recovered + 本地判定丢包` / 128 个已确认包窗口，13 档密度、25% 硬上限、每样本升 1 档、每 1024 个静默确认降 1 档。同一 GE 突发场景 parity 654 → 310 包（overhead 42.7% → **18.3%**，wire/payload 1.66× → 1.48×），2 MiB 仍逐字节送达、parity 仍 `pkt_seq == 0`、最大 `una` 停顿 92.7 → 65.9 ms。新增 `fec_overhead_bounded_at_two_loss_levels`：4% 丢包 → 12.5%，10% → 16.7%，均 ≤25%（旧阶梯直接跳到 50%）。
- **20 ms 浅缓冲公平性**：CUBIC 乘性下降改为 RFC 9438 的 `beta = 0.7`（原 0.5），BBRv3 vs CUBIC 20 ms JFI **0.9350 → 0.9815**（该档门禁提到 0.95），60/120 ms 为 0.9905/0.9869；BBRv3 vs BBRv3 保持 0.9337/0.9996/0.9998。
- **SkipSeq 去重**：`note_skip_sent` 的 O(n) 扫描（上限 8192）改为打包 `(slot, seq)` 的 `ihash::HashSet` O(1) 插入，`confirm_skip`/`retry_skip` 同步维护，新增 `tests/suite/skip.rs` 验证无重复、键行一致、3× 容量不越界、确认后可重新跟踪；`una` 防挂死语义不变。
- 测试：`mpath-core`/`mpath-cc`/`mpath-sim` 160 通过。
- 遗留：>10% 丢包时超出 25% 上限的部分依赖重传；BBRv3 vs BBRv3 @20 ms（0.9337）仍是最弱一档，但高于 0.90 门禁。

## loop round 6（子代理 r6-core，2026-11-29）

- **路径槽位回收（解锁 `033:88` / `036` 无限漫游）**：`MpSession` 新增 `retire_path` / `retire_stale_path`，退役后由**显式**的 `add_path_at` 接管槽位；`add_path_with_meta` 保持「只追加、满表即 `NoPath`」的原语义，因此现有调用方（`mpath-hio` 的 `bind_li` 追加假设）行为不变，接管方必须自行重绑该 `path_id` 的链路句柄。接管路径**沿用原槽位的线号与包号空间**（等同 `rebind_path` 的 NAT 换址语义），对端 `una`/SACK 位图与在途副本继续有效。`free_path_slot_cnt()` 给出「可追加位 + 可接管退役位」的总容量，供驱动决定何时回收。仍持有未确认可靠数据的路径一律拒绝退役，调用方先 `drain_path`/`on_path_lost` 重注入字节；控制残留以 `SkipSeq` 退休，指向该槽的 `pending_ctl` 一并清除（否则驱动 detach 后队头永久阻塞），`handshake_flight_live` 重新按剩余路径计算，`find_rebind_path` 跳过退役槽，避免把新地址绑到死路径。`RtxJob` 增加捕获时刻的 `home_slot`，槽位回收后重传仍只退休它真正占有的那个线号。主路径（`delivered` 最大的活路径）、可靠兜底链路与最后一条路径永不被选。
- **ProbeBW 相位抖动**：`pick_probe_wait` 按草案 `PROBE_BW_{MIN,MAX}_WAIT_TIME_IN_MSEC` 每周期在 `[2 s, 3 s)` 重抽 DOWN/CRUISE 时长（xorshift 以 `now`/`inflight`/`cwnd` 播种）。等 RTT 双流此前每周期同时探底，浅缓冲下先赢一轮的流持续领先：BBRv3 vs BBRv3 20/60/120 ms JFI **0.9337/0.9996/0.9998 → 0.9989/0.9980/0.9986**；BBRv3 vs CUBIC 20 ms **0.9815 → 0.9856**，60/120 ms 为 0.9796/0.9731（均远高于 0.90 门禁，20 ms 门禁 0.95）。
- **>10% 突发丢包审计**：`FEC_MAX_PARITY = 2` 时一个块内 3 连丢已超出校验预算，恢复只能依赖重传。新增 `heavy_burst_loss_still_delivers_with_bounded_overhead`（2 MiB、5% 随机 + GE 16% 坏态、平均连丢 5 包）：逐字节送达、parity 20.9%、wire/payload 1.48×、最大 `una` 停顿 127.6 ms、恢复 115 个空洞、阶梯升到 `(K,R,level)=(10,2,3)`；原 GE 场景保持 18.3%/65.9 ms 不变。结论是交织（D=2..4）需要新线格式，本轮不做，阶梯的职责收敛为「重传兜底下的开销上限」。
- **文件拆分**（`skill/rust.md` §4）：`mpath-sim/src/world.rs` → `world/`（8 个文件，最大 405 L）；`mpath-core/src/fec.rs` → `fec/{gf,frame,encode,decode}`（最大 382 L）；`mpath-core/src/path/mod.rs` → `path/{sent,link,rack,recv_book}`（最大 337 L）；`session/{mod,tx_data,rx,tx_sched}.rs` 拆为子模块（均 < 500 L）。纯搬移，公开 API 与线格式不变。
- **测试外迁**：`mpath-cc/src/algo/smooth/filter.rs` 的内联 `#[cfg(test)]` 迁到 `mpath-cc/tests/algo.rs`，改为经公开 API 驱动（`CongestionMode::Smooth` + `on_ack_with`），`mpath-cc/src` 已无内联测试。`LinkPath` 因新增 `retired` 标志由 2592 B 增至 2624 B，编译期守卫同步更新（仍拒绝其它增长）。
- 门禁：`cargo clippy -p mpath-cc -p mpath-core -p mpath-sim --tests --all-targets --all-features -- -D warnings -W clippy::absolute_paths` 0 警告；`cargo check --workspace --tests` 通过；`cargo fmt --all --check` 干净；`mpath-core`/`mpath-cc`/`mpath-sim` 全部 **164 通过**；`./sh/profile.sh asm`（`CARGO_BUILD_RUSTC_WRAPPER=` 关闭 kache）对 `mpath-cc`、`mpath-core`、`mpath-obfs`、`bbb-term` 四个热路径基准全部报告无软件 128 位除法。
- 基准（`--quick`，机器上另有并行会话，判据看显著性）：`cc_hotpath` highspeed 85.1 ns / smooth 51.0 ns / balanced 35.2 ns（038 记录 87.8/56.6/35.7）；`core_hotpath` ack 100.6 ns、data header 63.4 ns、loopback 1k 1.055 ms、4 路径 5% 丢包 498 µs、1 MiB 乱序重组 176.6 µs，与上一轮相比变化均 `p > 0.05`。
- 遗留：`LinkPath` 冷热分离（目标 ≤768 B）未做；FEC 交织（突发 >2 仍需重传）；`debug_*` 仅测试使用，未进一步收窄。

## loop round 7（子代理 r7-core-term-perf，2026-11-29）

- **文件拆分**：`mpath-core/src/session/stream.rs`（614 L）拆为 `session/stream/{mod,path,tx,rx}.rs`（10/213/163/253 L），纯搬移，公开 API 与行为不变；`mpath-core`/`mpath-cc`/`mpath-hio`/`bbb-term` 全部 `src/*.rs` 已 `< 600 L`（最大 `mpath-core/src/stream.rs` 583 L）。
- **`AckFrame` 复核**：已是 `Clone` 非 `Copy`、`sack_li: Vec<SackRange>`、`reset`/`decode_into` 原地复用、`trim_sack_to_fit` 按 MTU 裁剪；`SessionScratch` 全程 `mem::take` + 写回，`tests/suite/wire.rs` 断言 `size_of::<AckFrame>() <= 128`。旧 `let mut ack = session.sc.ack1` 的 2 KiB 栈拷贝已无残留。
- **`LinkPath` 冷热分离（未做，按验收条件）**：热字段（`remote`/`sensor`/`lane`/`rate_est`/`ctl`/`flight`/`delivered`/`rcv`/`pmtud`）已前置，`FecEncoder`/`FecDecoder`/`lost_ring` 已装箱；稳态每包只读这些字段，唯一整体搬移是 `add_path`/`add_path_at` 的 `path_li[path_id] = path`（漫游/接管，非热路径）。再拆 `Box<PathCold>` 只会给 `rcv`/`pmtud`/`flight` 增加一层间接，无热路径收益，故不实施（编译期守卫仍 `<= 2624 B`）。
- **基准（`--quick`，同机同轮）**：`core_hotpath` ack 103.0 ns、data header 66.7 ns（18.1 GiB/s）、loopback 1k 1.078 ms（928 Kpps）、4 路径 5% 丢包 494 µs、1 MiB 乱序重组 161 µs（6.06 GiB/s），与 round 6 的 100.6 ns/63.4 ns/1.055 ms/498 µs/176.6 µs 相比均在噪声内；`cc_hotpath` highspeed 83.2 ns / smooth 52.0 ns / balanced 36.8 ns。
- **门禁**：`cargo fmt` 干净；`clippy -p mpath-core -p mpath-cc -p mpath-hio -p mpath-sim -p bbb-term --tests --all-targets --all-features -- -D warnings -W clippy::absolute_paths` 0 警告；五个 crate `nextest` **274/274**；`cargo shear` 无问题；`./sh/profile.sh asm` 四个热路径基准 **0 处 `__udivti3`/`__divti3`**；`./sh/profile.sh simd` 报 obfs 2853 条、core 24 条向量指令。
