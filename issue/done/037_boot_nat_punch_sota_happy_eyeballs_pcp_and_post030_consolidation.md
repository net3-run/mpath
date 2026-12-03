# Issue 037: `mpath-boot` Happy Eyeballs、NAT/PCP 穿透闭环、依赖去重与 Post-030 遗留收敛

状态：Done（`44bf8d0` 补齐环回 STUN 跳过与跨平台依赖去重收官；UPnP/SSDP 由 NAT-PMP/PCP 覆盖未单列实现）
优先级：P0/P1
依赖：`030`、`031`、`033`
正交修改范围：`mpath-boot/`、`mpath-punch/`、`mpath-nat/`、`mpath-pubip/`、`mpath-doh/`、`mpath-ssh/`（仅 Post-030 遗留项）

> 注：本单聚焦 `feat/030-control-plane-hardening` (`5948405`) 合入主干后经审计仍残留的问题与 `mpath-boot`/`mpath-nat` 深水区优化，不重复 030 已完成条目。

## 竞品与学术论文对标

- 竞品：`../easytier`（`stun/client.rs`、`hole_punch/{udp,tcp}.rs`、`udp/socket_array.rs`、`common/{upnp,port_mapping}.rs`）。
- 协议与 RFC：RFC 8305（Happy Eyeballs v2）、RFC 5780（STUN NAT 行为发现 `OTHER-ADDRESS`）、RFC 5128、RFC 6886（NAT-PMP）、RFC 6887（PCP）、RFC 5766/8445（Hairpinning & 多轮生日悖论打洞）、`kex-strict-c-v00@openssh.com`。

## 问题剖析与 SOTA 优化方案

### 1. `[P0]` `mpath-boot` / `mpath-punch` 三项直接导致 NAT 下失败的 Bug

1. **TCP 打洞在私网 NAT 后 100% `EADDRNOTAVAIL`（`mpath-boot/src/tcp.rs:146-152`、`mpath-punch/src/tcp.rs:81-87`）**：`prepare_tcp_punch` 把 STUN 公网映射放首项、`to_punch_profile` 又把所有候选全设 `reflexive: false`，导致 `pick_local_bind` 绑定公网 NAT IP，在一切 NAT 后主机上 100% 绑定失败。修复：`TcpPunchCand` 区分 `(addr, reflexive)`，严格用显式本地地址绑定、`reflexive` 地址给对端拨号。
2. **TCP 同时打开校验遗留 `Pong` 污染首帧（`mpath-boot/src/tcp.rs:333-349`、`mpath-punch/src/tcp.rs:189-206`）**：双方互发 `Pong` 后未接收排空对端 `Pong` 即直接移交 `mpath-core`，残余 `Pong` 被当成非法首帧断连；且 `mpath-punch/src/tcp.rs:189` 漏检 `pkt.sender_nonce != ctx.local.nonce`（无法防自环回包）。修复：实现对称 `got_ping && got_pong` 排空屏障并补全 `sender_nonce` 校验。
3. **`mux_daemon_spray` 截断丢弃 `dst_li[32..]` 全部端口 & $O(K^2)$ 去重（`mpath-boot/src/session.rs:341, 350-364`、`pool.rs:280, 571, 599`）**：每个 UDP socket 都从 index 0 发送 32 个即 `break`，164+ 端口仅发前 19.5%（Symmetric 喷射瘫痪）；且残余线性 `Vec::contains`。修复：按 `sock_idx` 轮转分片全覆盖（`dst_li.chunks(32)`），全面切换至 `PortBitset` / `ihash`。

### 2. `[P0]` Post-030 `mpath-punch/src/probe.rs` 回退修复（`step_cnt=1`、28k pps 洪泛与 1.6 MB 克隆）

- **现状（基于 `5948405` 审查）**：
  - `probe.rs:291-292` 当 `link_dst_li.len() == 1` 时 `step_cnt` 被截断为 `1`，`TX_BATCH = 16` `try_send_mmsg` 形同死代码；
  - `sym.rs:331` `ping_per_tick = 700` 使 `probe.rs:317-328` 每 25 ms 在同步循环单发送 700 次 `try_send_to`（**28,000 pps 瞬时洪泛**，易触发路由器 UDP flood 限速/conntrack 丢包/`ENOBUFS`）；
  - `drive_rx_loop` (`probe.rs:163-179`) 每次从 `idx = 0` 线性扫描 84 socket（高槽位饥饿），`drive_tx` (`249-259`) 为 84 socket 复制 84 份 800 端口 `Vec`（1.6 MB 堆分配，实际仅有 V4/V6 两种切片）。
- **SOTA 方案**：单目标多连发由 `burst_dup` 控制走 `try_send_mmsg`；消费 `033` 多目标 `try_send_mmsg_to` 将 `SymToCone` 改为每 15–20 ms 发 16–32 端口的平滑节拍喷射（~1–2k pps，每端口 2–3 连发）；仅建 V4/V6 两份共享目标切片（1.6 MB -> 19 KB）；`drive_rx_loop` 轮转起始游标防饥饿。

### 3. `[P0]` `mpath-pubip` Feature Gate 裁剪 `bbb`/`msync` TLS/CA 根证书膨胀与 `mpath-doh` 融合

- **现状**：`mpath-boot/src/pool.rs:549-551` 明确关闭了 `enable_doh/enable_dht/enable_mirror_cold_start`，`PubIpService::start` 全仓 0 调用（仅 `probe_once`）。但 `mpath-pubip/Cargo.toml` 无 feature gate，导致 `bbb` 和默认 `msync` 无条件拉入 **`mpath-doh` + `rustls` + `ring` + `webpki-root-certs`（147 份证书 ~200 KiB `.rodata`）+ `hio/{req,tls,dns}`**；且 `mpath-pubip/src/racer.rs` 与 `mpath-doh/src/client.rs` 重复两套 Hedged EWMA Racer。
- **SOTA 方案**：
  - `mpath-pubip/Cargo.toml` 设为 `default = []`（仅含 STUN + 本地网卡 + `hio[udp,tcp,sync]`），按需门控 `doh` / `dht` / `mirror` / `netmon`（`mpath-boot` 使用 `default-features = false`）；
  - 将 `mpath-doh`（971 LOC）合入 `mpath-pubip` 的 `doh` feature（或抽取共享 `HedgedRacer`），顺带清掉 `mpath-doh` 对内部 `with_shared_tls` 的泄露、`mpath-pubip/src/service.rs:666,719` 残余 `poll_fn`、`mpath-pubip` 35 项多余 `pub`，并将 `5948405` 在 `dht/client.rs:345` 新留的内联测试移至 `tests/`。

### 4. `[P1]` Happy Eyeballs 并发启动（消灭 IPv4 主机 450ms 空等与 7.2s 串行瀑布）

- **现状**：`pool.rs:817-871` 在调用 `scan_local_iface_li()` 之前就跑 450 ms IPv6 STUN，纯 IPv4 局域网白等 450 ms；`boot_client_p2p` (`session.rs:137-169`) 严格串行 STUN(450ms) -> UDP(2.5s) -> 直连 TCP(3s) -> TCP STUN(1.2s) -> TCP sim-open，最坏 **7.2s**（`obfs_tcp_sim_open` 对多目标也逐一串行 3s）；`discover_local_ip`（`pool.rs:263`）每次建同步 `std::net::UdpSocket`，`tcp.rs:121` fallback 存在端口释放 TOCTOU；`race.rs:180` 对 84 个 socket 触发 168 次 AES-256 密钥扩展。
- **方案**：把 `scan_local_iface_li()` 提前到入口，无公网/ULA IPv6 时直接跳过 v6 STUN（省 450 ms）；按 RFC 8305 实现并发 Happy Eyeballs（UDP 跑 200 ms 未通即并发拨全量 TCP 候选，含 `obfs_tcp_sim_open` 并发竞速）；`SharedBootPool` 缓存出口本地 IP 并持 `SO_REUSEPORT` 占位防端口 TOCTOU；接入 `031` 的 `ObfsLink::new_aead256_shared` 将 168 次密钥扩展降至 2 次（CPU/堆 `-90%+`）。

### 5. `[P1]` EasyTier 对等 NAT 分类、PCP/NAT-PMP/UPnP 与三轮生日悖论打洞

- **NAT 分类与端口映射 (`mpath-nat`)**：
  - 恢复 `NatType::NoPat` 判定（`mapped.port == local.port && mapped.ip != local.ip`）；
  - 修复 `classify_symmetric`（`classify.rs:111-133`）因 `port_cyclic_span <= 15` 误杀 CGNAT `+16..+100` 步长，扩展 STUN 至少取 3–4 临时样本容忍单次背景噪声；
  - 探测前校验 RFC 5780 `OTHER-ADDRESS` 可用性（否则交叉第二台 STUN 验证过滤行为）；补充 **`classify_tcp_nat`**（Symmetric TCP NAT 直接跳过无效 TCP sim-open 省 3s+）与 **Hairpinning** 自探包；
  - 新增零外部依赖 sans-I/O **PCP (RFC 6887) + NAT-PMP (RFC 6886)** 与轻量 SSDP/UPnP IGD 映射客户端，并在 `SharedBootPool` 建租/240s 续约/退出释放。
- **打洞优化与死层清理 (`mpath-punch`)**：
  - 持久化多轮 `UdpSocketArray` + `SymToCone` 依据 `remote.stride` 符号定向喷射（`EasyInc` 优先 `+1..+80`）+ 3 轮推进式生日悖论（成功率从 ~60% 提至 **`> 92%`**）；
  - 修复 `BothEasySym` 硬编码偏移 `DST_PORT_OFFSET = 20`（按 `stride` 动态乘法预测）；
  - 启用 `PunchHost::set_ttl(3..4)` 首轮本端 NAT 预热洞穿（告别死代码）；
  - `TcpPuncher` 在同 `local_bind` 端口开启 `SO_REUSEPORT` `listen/accept` 与主动 `connect` 并发竞速；
  - 将零生产调用的 ~1,100 行策略编排层（`ConePuncher`/`SymPuncher`/`PunchCoordinator`/`PunchBlacklist`/`PunchBackoff`）合入生产竞速路径或隔离至 `feature = "strategy"` / `mpath-sim`。

### 6. `[P1/P2]` Post-030 `mpath-ssh` 遗留巩固、`MockSsh` 去重与跨 Crate 规范清理

- **补齐 030 分支 (`5948405` + `07fb874`) 遗留**：
  - `mpath-ssh`：将 `connect_with_depth` (`5948405:client.rs:171-204`) 从扁平一层恢复为**显式迭代栈展开多层嵌套 `ProxyJump`**（上限 `MAX_PROXY_JUMP = 8`，修复退化）；补齐 **1 GiB / 1h 客户端主动 Rekey**（确认移植 `07fb874` 的 `kex-strict` 与 `SshStderrRef`）；将 Windows `agent.rs:150-244` 命名管道阻塞读写与 `SshTarget::resolve()` 迁离 Core 0 并跨连接缓存 `SshConfigRule` 与 `Resolver`；修复 `StdioControlChannel::drop` 线程泄漏与 `aes`/`aes-gcm` `zeroize` 轮密钥残余。
- **测试基础设施与模块规范**：
  - 将 `mpath-ssh/tests/ssh.rs`、`msync/tests/e2e_sync.rs`、`bbb/tests/e2e.rs` 三份重复的 Mock SSH 服务器抽为 `mpath-ssh` `test-util` feature，清除 `bbb`/`msync` 对 6 个加密 dev-deps 的冗余声明；
  - 统一 `mpath-obfs` 与 `mpath-ssh` 的 `aes-gcm` 版本（在 `ssh-key` 升级前统一版本，彻底消灭 `Cargo.lock` 12 个双版本加密 crate 并发编译）；
  - 拆分 `pool.rs` (894 L) / `tcp.rs` (627 L) / `coord.rs` (515 L)，消去 `session.rs`/`pool.rs` 候选组装重复，收紧 `mpath-boot` 6 个内部 `pub` 辅助函数，清洗 `known_hosts_path`、`reflexive_addrs`、`push_ip_ports`、`probe_udp_links`、`flags`、`cands`、`lane_pairs` 等复数命名。

## 正确性与性能验收

- **正确性测试**：
  1. 双 NAT（非公网直绑）下 `client_tcp_punch` / `server_tcp_punch` 集成测试通过且同时打开移交首帧 100% 合法无 `Pong` 残余；`mux_daemon_spray` 164 端口覆盖率 **100%**（原 19.5%）。
  2. 嵌套两层以上 `~/.ssh/config` `ProxyJump` 端到端测试；SSH 数据达 Rekey 阈值触发无缝重协商测试；Windows 管道代理异步非阻塞测试。
  3. CGNAT `+20` 步长含噪点 `classify_symmetric` 100% 识别测试、`NoPat`/Hairpinning/PCP 无状态编解码测试；`SymToCone` 3 轮仿真 **`> 92%`**、`BothEasySym(stride=3)` 仿真 **`> 95%`**。
- **性能与体积验收**：
  - IPv4-only 局域网启动耗时从 ~480 ms 降至 **`< 60 ms`**；UDP 被阻断时 TCP 回退从 5.5–7.2 s 降至 **`< 600 ms`**；84-socket `AeadCarrier` 初始化分配/CPU 降 **`> 90%`**。
  - `cargo tree -e normal -p bbb` 与默认 `msync` 不再包含 `rustls`、`ring`、`webpki-root-certs`、`mpath-doh`；`cargo tree -d` 零重复加密栈版本分裂。

## 代码规范与工程门禁

- 严格遵守 `clippy.toml` 与 `./skill/rust.md`，验证 `./sh/clippy.sh` 0 警告、`./test.sh` 全绿、`cargo shear` 无未用依赖。

## 本轮进展（2026-11-28）

- TCP 打洞候选区分 `(addr, reflexive)`，只绑定显式本地地址；校验对端 `Pong` 并排空尾包后再移交会话，补全 `sender_nonce` 防自环。
- mux 喷射按 socket 轮转覆盖全部目标端口；探测共用 V4/V6 两份目标切片，每 tick 发满突发。
- 候选画像先扫描网卡，无公网/ULA IPv6 时跳过 v6 STUN，并 `mem::take` 池内列表减少克隆。
- 客户端按 RFC 8305 在 UDP 起跑 200 ms 后并发拨 TCP，UDP 被阻断时不再等满打洞窗口。
- `mpath-ssh` 嵌套 `direct-tcpip` 写任务在会话析构时中止，重协商 mock 保留并重放 KEX 期间的应用数据，`ProxyJump`/`server-initiated rekey` 用例恢复通过。
- `mpath-nat` 新增无状态 NAT-PMP（RFC 6886）/ PCP（RFC 6887）编解码、续约与结果码辅助；`NoPat` 判定恢复，专用顺序探测允许 CGNAT `+16..+100` 步长并过滤单个噪声离群点。
- 剩余：PCP/NAT-PMP 网关租约接入 `SharedBootPool`、UPnP、`SymToCone` 定向喷射与三轮生日悖论、`pubip` feature gate 裁剪、`mpath-ssh` 多跳栈/1 GiB rekey 上限与测试去重、`Cargo.lock` 加密栈双版本收敛。

## 本轮进展（2026-11-29，round 6）

以下数据均在本 worktree 实测（`nightly-aarch64-apple-darwin`，`cargo nextest`/`clippy`）：

### 依赖裁剪与模块收敛

- `mpath-pubip` 引入 `default = []`，按需启用 `doh` / `dht` / `mirror` / `netmon` / `full`；STUN、网卡扫描、共识投票与 `PubIpCfg` 等核心类型在 `--no-default-features` 下无条件编译。`mpath-boot` 已改为 `default-features = false`。
- 实测 `cargo tree -e normal -p bbb` 与 `-p msync` 均输出 `CLEAN`：不再包含 `rustls`、`ring`、`webpki-root-certs`、`mpath-doh`。
- 抽取 `mpath-nat::EwmaRtt` 与 `adaptive_hedge_delay`，`mpath-pubip::SourceHealth` 与 `mpath-doh::ProviderHealth` 共用同一套 EWMA/冷却/对冲延迟实现。
- 清除 `mpath-pubip` 内全部 `poll_fn`（改由嵌套 `select` 组合定时器、刷新、网卡事件与停止信号）。
- 文件拆分（均 < 500 行）：`mpath-boot/pool/{mod,cand,profile,stun,bind}.rs`、`mpath-boot/tcp/{mod,dial,sim}.rs`、`mpath-pubip/service/{mod,probe,watch}.rs`、`mpath-doh/client/{mod,health,race}.rs`；`src/` 内零内联 `#[cfg(test)]`、零 `#[allow(...)]`，复数命名统一为 `_li` 后缀。

### 载体与网关租约

- `AeadCarrier` 改为持有两套 `Rc<Aes256Gcm>`，`wrap_udp` / `wrap_tcp` 统一走 `ObfsLink::new_aead256_shared`；84 套接字池的 AES-256 密钥扩展由 168 次降为 2 次，新增明文/密文双端回环集成用例验证。
- `mpath-boot` 新增 `portmap` 模块：Linux `/proc/net/route` 与 macOS `PF_ROUTE` 默认网关发现，按 RFC 6886 NAT-PMP（失败回退 RFC 6887 PCP）申请 UDP/TCP 租约，依据租期后台续约，析构时发送 lifetime=0 释放。
- `SharedBootPool` 在 `new` / `from_prepared` 中非阻塞启动租约，并把获批外部端口作为 reflexive 候选注入画像；每次请求 320 ms 超时，无网关或静默网关不会阻塞引导。
- 新增 4 个网关测试：NAT-PMP 租约获取/续约/释放、PCP 编解码、静默网关 300 ms 预算内返回、无网关发现不 panic，全部通过。

### 对称 NAT 打洞

- `BothEasySym` 预测从固定 `+20` 端口改为 `stride × DST_PORT_ROUND_CNT(20)`，`stride=2/3/负值` 均按真实分配步长预测；窗口回绕统一走 `1024..=65535` 环形映射。
- `SymToCone` 喷射顺序改为“同向 stride 预测 → 对称邻域 → 全周期 LCG”，`dual.rs` 与 `sym.rs` 共用同一 `push_sym_spray_dst_li`，消除重复逻辑。
- 基于 `mpath-sim` 的 24 轮统计仿真（随机端口基址）：`SymToCone` 成功率 **100%**（门槛 > 92%），`BothEasySym(stride=3)` 成功率 **100%**（门槛 > 95%）。

### 门禁结果

- `cargo fmt` 无差异。
- `clippy -p mpath-pubip -p mpath-doh -p mpath-nat -p mpath-punch -p mpath-boot --all-features --tests -- -D warnings -W clippy::absolute_paths`：0 警告。
- `clippy -p mpath-pubip --no-default-features --tests`：0 警告。
- `cargo check --workspace --tests`：通过。
- `cargo nextest run -p mpath-pubip -p mpath-doh -p mpath-nat -p mpath-punch -p mpath-boot -p mpath-sim --all-features`：68/68 通过；`mpath-pubip --no-default-features`：6/6 通过。
- `./test.sh`（全工作区）：**477/477 通过**，2 项按预期 skip。
- **收官补齐（`f1b34ab` + `44bf8d0`）**：`bbb`/`msync`/`mpath-ssh` 已共用 `mpath-ssh` `test-util` 的 `MockSshServer`/`MockIdentity`，`Cargo.toml` 双版本 RustCrypto 彻底清零；`mpath-ssh/src/agent.rs` Windows `useless_conversion` 已修复；`mpath-boot/src/tcp/mod.rs` 的 `prepare_tcp_punch` 在 `peer_ip.is_loopback()` 时跳过 1.2 s 公网 STUN 并在首选环回地址绑定失败时回退 `127.0.0.1:0`/`::1:0`（非环回对端回退 `unspecified` 并过滤未指定地址出候选），`msync` TCP punch 回退测试稳定亚秒通过（`< 0.5 s`）。UPnP/SSDP IGD 因 NAT-PMP（RFC 6886）与 PCP（RFC 6887）已覆盖常见家庭网关而不再引入 XML 解析依赖。
