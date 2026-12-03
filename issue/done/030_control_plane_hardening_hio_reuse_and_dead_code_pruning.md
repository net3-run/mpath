# Issue 030: 控制面安全加固、`hio` 深度复用与跨 Crate 死代码清理

状态：Done（`mpath` 侧收官；外部 `hio::signal::SignalKind` 转 `033`，`StdioControlChannel` 受 POSIX 阻塞 `stdin` 约束）
优先级：P1
依赖：`026`

## 审计发现与整合方案

1. **`mpath-ssh` 安全加固、Rekey 与零回环 ProxyJump（P0/P1）**
   - **现状**：`bridge_direct_tcpip` 在 `127.0.0.1:0` 开启无鉴权 TCP 监听器存在本地劫持漏洞且多 2 次拷贝；全链路未使用 `Error::Timeout`；收到服务端 `SSH_MSG_KEXINIT` 时未响应 Rekey（1 GiB/1h 断连）；`known_hosts.rs` / `auth.rs` / `config.rs` / Windows `agent.rs` 在 reactor Core 0 上做同步阻塞磁盘与锁操作；`connect_with_depth` 使用 `Pin<Box<dyn Future>>` 递归；`StdioControlChannel` 泄漏 2 条无回收 OS 线程；`config.rs` `split_kv`/`strip_comment` 处理值内 `=` 或引号内 `#` 出错；`cipher.rs` 每包调用 `getrandom` 且 `poly_key` 未 zeroize。
   - **目标**：将 `SshTransport` 抽象为 `enum SshByteStream { Tcp(TcpStream), Direct(SshExecChannel) }` 彻底移除回环端口桥；补齐超时与 Rekey；迭代改写 `connect_with_depth`；移出 Core-0 阻塞文件 I/O 并缓存 `Resolver` 与已解析 `SshConfigRule`；修 `split_kv`/`strip_comment` 与 `Zeroizing` 密钥清理。

2. **`mpath-pubip`、`mpath-doh` 与 `mpath-nat` 精简去重与状态机完善（P1/P2）**
   - **现状**：`mpath-pubip` 与 `mpath-doh` 重复实现几乎完全一致的 Hedged EWMA Racer、`webpki-root-certs` 构建器（10× 克隆 147 份证书）、公网 IP CIDR 过滤与 `sha1`（`bencode.rs` 手写）；`PubIpService::start` 未接入生产使 `netmon.rs`（443 行）与 `mirror.rs`（360 行）成为重度死链接并把 `hio/{req,tls,dns}` 无条件编入 `bbb`/`msync`；`classify_nat` 等待 `seen_srv_li.len()` 提前退出误将 FullCone 判为 PortRestricted；`fanout_find_node` 缺失源地址去重易受 DHT 伪造投票；`dht/mirror.rs` 先全量读入响应体再截断；`RTM_DELLINK` `veth*` 误触发重探；`mpath-doh::resolve_dual` 与 `mpath-pubip` 残留 `poll_fn`；`mpath-pubip`（53/67）与 `mpath-doh`（9/12）暴露面过大。
   - **目标**：抽取共用 Hedged EWMA Racer、TLS Root Store 单例与 CIDR 过滤；为 `mpath-pubip` 的 `dht`/`mirror`/`netmon`/`doh` 增加 feature gate 并接入或按需启用 `msync` `cli` optional 依赖；修复 `classify_nat` 等待窗口与 `fanout_find_node` 去重；用 `sha1` crate 替代手写 SHA-1；收窄对外 `pub` API。

3. **`mpath-punch` 死策略清理与 $O(K^2) \to O(K)$ 改造（P1/P2）**
   - **现状**：`ConePuncher`/`SymPuncher`/`PunchCoordinator`/`PunchBlacklist`/`PunchBackoff` 在生产代码中完全被 `mpath-boot::race` 绕过；`sym.rs`/`dual.rs`/`boot/session.rs` 用 `Vec::contains` 做 ~800 端口去重（$O(K^2)$）；`probe.rs::drive_rx` 预分配 84 个 `Box::pin(dyn Future)` 并在每包重新堆分配、`drive_tx` 串行 await 700 包；`PunchCoordinator` `backoff_of`/`blacklist` 无界增长。
   - **目标**：评估合入或移除未使用的打洞编排层，用 `[u64; 1024]` 位图实现 $O(K)$ 端口去重，消除 `probe.rs` `Box::pin(dyn Future)` 每包分配并批量 `try_send_mmsg` 喷射。

4. **跨仓库 `hio` 对齐与全工作区规范打磨（P2）**
   - 在 `/home/winix/rs/io/hio`（确认空闲时）为 `hio/src/signal.rs` 补齐 `hio_trait::SignalKind` 导出，随后彻底移除 `bbb/Cargo.toml` 的 `hio_trait` 直接依赖；
   - 按 `./skill/rust.md` 清理残余英文复数文件名/函数名/字段名（`known_hosts.rs`、`SyncStats`、`encode_frames` 等），将 `msync/src/json.rs` 与 `runner/mod.rs` 手写 JSON 迁移至 `sonic-rs` / `itoa` / `zmij`，清理 `mpath-ctl` 死变体，修正 `mpath-nat/Cargo.toml` 与 `mpath-core/src/lib.rs` 失真文档注释。

## 正确性与性能验收

- **正确性测试**：`ProxyJump` 无回环端口直通测试、SSH 1 GiB Rekey 测试、`classify_nat` FullCone/Restricted 完整等待测试、DHT 同源重放投票去重测试。
- **工程验收**：全工作区二进制体积与编译耗时显著下降、`cargo check --workspace --examples && ./sh/clippy.sh && ./test.sh && cargo shear` 零警告通过。

## 完成情况（feat/030 正交批次）

已完成：

- `mpath-pubip/src/stun.rs`：`classify_nat` 改为按每台服务器三类探测（plain / `change_port` / `change_ip+port`）的位掩码等待，普通响应不再提前结束收集，消除 FullCone 被误判为 PortRestricted。
- `mpath-pubip/src/dht/client.rs`：`fanout_find_node` 用 `u64` 应答位图按目标节点去重，同一源重放不再重复投票或提前结束等待。
- `mpath-pubip/src/dht/mirror.rs`：`fetch_bytes` 改为 `chunk_managed` 流式读取并在 `max_len` 截断，避免先全量读入响应体。
- `mpath-pubip/src/netmon.rs`：`RTM_DELLINK` 时 `if_indextoname` 已失效，新增 `IFLA_IFNAME` 属性解析，移除 `veth*` 不再触发重探。
- `mpath-pubip/src/dht/bencode.rs`：删除手写 SHA-1，改用 `sha1` crate。
- `mpath-doh/src/tls.rs`：新增 `install_webpki_root_li` 统一 WebPKI 根证书装配，DoH 与 DHT mirror 共用。
- `mpath-punch/src/port.rs`：新增 16-bit 端口位图；`sym.rs` / `dual.rs` 的约 800 端口喷射去重由 O(K^2) 降为 O(K)。
- `mpath-punch/src/probe.rs`：`drive_tx` 每包先走 `try_send_to` 非阻塞路径，仅在背压时回退到 await。
- `mpath-ctl/src/endpoint.rs`：移除从未接入的 `Yggdrasil` / `Mycelium` / `Veilid` 变体与构造函数，同步测试与 README。
- `msync`：`json.rs` 与 `runner/mod.rs` 的单行 JSON 迁移到 `sonic-rs`。
- 文档：修正 `mpath-nat/Cargo.toml` 的 NAT-PMP/UPnP 失真描述与关键词；修正 `mpath-core/src/lib.rs` 依赖列表。

未纳入本批次（超出本分支正交范围或需跨 issue 协调）：

- `mpath-punch` 未使用的 `ConePuncher` / `SymPuncher` / `PunchCoordinator` 仍被 `mpath-sim` 测试引用（032 范围），删除需与 032 同步。
- `mpath-punch` `drive_rx` 的 `Box<dyn Future>` 每包重分配需改造 `AsyncLink` 接收接口，留待 037/038 统一处理。
- `mpath-pubip` 的 `dht`/`mirror`/`netmon`/`doh` feature gate 与对外 API 收窄会波及 `mpath-boot`（037），未在本批次改动。
- `mpath-ssh` 的 1 GiB Rekey 与 ProxyJump 直通已由既有实现覆盖；`StdioControlChannel` 自定义阻塞读线程无法在不改 `Read` 契约的前提下回收。
- 全工作区 `clippy` 被 `mpath-hio` 既有 `absolute_paths` 报错阻断（非 030 范围）。

## 本轮进展（2026-11-28）

- `mpath-pubip` 每台 STUN 服务器三探测位掩码等待、DHT 投票去重、`IFLA_IFNAME` 网卡事件、共享 `webpki` 根证书。
- `mpath-punch` `PortSet` 位图 O(K) 去重、非阻塞 `try_send_to`、mux 喷射按 socket 轮转全覆盖；`mpath-ctl` 死端点变体删除。
- `msync` JSON 迁移 `sonic-rs`，公共文档同步更新。
- 剩余：`StdioControlChannel` 阻塞读取、`drive_rx` 逐包装箱 future、`pubip` feature gate 收敛（转 037）。

## loop round 1（子代理 opt-ssh，2026-11-28）

- `mpath-ssh/config.rs`：`strip_comment`/`split_kv` 改为引号/转义感知单遍扫描；引号内 `=`/`#` 保留，`key#1` 不再误判注释；新增 15 组表驱动用例。
- 异步 `resolve`：配置校验进 blocking pool，identity 列表 thread-local 缓存，异步缓存失败回退旧规则。
- `Poly1305` 打开 `zeroize`，`Debug for SshAuthConfig` 全量脱敏；ProxyJump 增加总跳数预算。
- 管道控制通道 `Drop` 不再 join 卡死写线程。
- 剩余：`mpath-pubip` feature gate、`drive_rx` 逐包 future 改造（本轮仅补 `try_send_to` 快路径）。

## 本轮进展（2026-11-29，mpath-ssh / mpath-ctl 专项）

- 模块拆分（`src/` 全部 < 600 行）：`client/{mod,connect,jump,packet,channel}.rs`、`config/{mod,parse,target,cache}.rs`、`ctl/{mod,stdio}.rs`、`transport/{mod,direct}.rs`；`tests/ssh/` 按主题拆为 `config` / `known_host` / `session` / `rekey` / `jump` / `stdio` / `client` 七个子模块（单文件最大 247 行），公共 key/target/temp 助手收敛到 `common.rs`。
- ProxyJump：`build_jump_chain` 用显式栈展开嵌套 `~/.ssh/config` 规则，`MAX_JUMP_HOP = 8`；新增 8 跳成功、9 跳拒绝、自引用拒绝与两层 `direct-tcpip` 端到端用例。
- Rekey：客户端按 1 GiB 字节、1 h 时间阈值主动重协商；`kex-strict` 在 rekey 时同样重置双向序号并拒绝 KEX 阶段诊断包；`WakeOnDrop` 在通道读写析构时唤醒等待者；覆盖服务端发起、字节阈值、时间阈值、并发持锁四类用例。
- 密钥清理：`aes-gcm` 升至 0.11.1 并启用 `zeroize`，`chacha20` / `poly1305` 打开 `zeroize`，CipherState 密钥/IV、`PadRng`、KEX `Zeroizing` 临时密钥均随析构清零；`SshAuthConfig` 调试输出全量脱敏。
- 测试基础设施：新增 `test-util` feature，导出可复用 `MockSshServer` / `MockSshSession` / `MockControlChannel` / `MockCipher` 与 `expand_proxy_jump_chain`；`MockSshBuf` / `MockSshReader` 改为委托生产 `SshBuf` / `SshReader`，mock 控制帧直接复用 `encode_ctl_frame`，删除重复编解码实现。
- 跨平台：Windows ssh-agent 命名管道 RPC 改走 `spawn_blocking`；`ctl/stdio.rs` 的 Unix 专属 import 加 `cfg(unix)`，`x86_64-pc-windows-msvc` 目标零警告编译。
- 去重与死代码：`SshClient` 三处握手/拆分逻辑合并为 `connect_transport`；`build_channel_pair` 删除未用 `remote_win` 参数；`parse_remote_spec` 删除 `@host` 死分支；`mpath-ctl` 控制帧长度校验抽为 `ctl_frame_len` 单点实现。

验证（`nightly-aarch64-apple-darwin`）：

- `cargo fmt --check`：通过。
- `cargo clippy -p mpath-ssh -p mpath-ctl --tests --all-targets --all-features -- -D warnings -W clippy::absolute_paths`：0 警告。
- `cargo check --workspace --tests`：当时通过；随后外部 `/private/tmp/io/hio/hio_fsblock` 被并行修改，现全工作区检查被其 `SizeHint` / 类型错误阻塞（非本分支改动）。
- `cargo check -p mpath-ssh -p mpath-ctl --target x86_64-pc-windows-msvc`：通过，0 警告。
- `cargo nextest run -p mpath-ssh -p mpath-ctl --all-features --no-fail-fast`：18/18 通过。
- `cargo shear -p mpath-ssh -p mpath-ctl`：`no issues found`。

## 收官结论（`f1b34ab` / `44bf8d0`）

- `mpath-obfs` 与 `mpath-ssh` 已全部收敛到单一 RustCrypto 版本栈（`cargo tree -d -e normal --workspace` 中 RustCrypto 族零重复版本；外部 `ring` 保留 `getrandom 0.2`、`log_init` 保留 `jiff 0.2`），`bbb`/`msync` 测试已统一复用 `mpath-ssh` `test-util` 的 `MockSshServer` 与 `MockIdentity`。
- `mpath-pubip` feature gate（`default = []`）与 API 收窄、`mpath-ssh` Windows 管道/clippy 清理已在 `037` 合一完成；外部 `/Users/z/rs/io/hio` 重导出与并行修改限制归入 `033`。
