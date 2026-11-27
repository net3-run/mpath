# Issue 021: `mpath-boot` 通用打洞提取、`mpath-qio` 多会话 `QioMpMux` 与 `mpath-ssh` 跨平台加固

状态：Todo
优先级：P0
依赖：`019`

## 对标方案与设计

1. **提取 `mpath-boot`**：
   - 将 `msync/src/bootstrap.rs` 中通用的双栈四通道 UDP 池绑定（公网 v4/v6 + 覆盖网/LAN v4/v6）、并行 STUN 反射、`DualPunchRace` 热加路径、对称/锥形 NAT 打洞及 TCP 直连/同时打开兜底逻辑抽离至 `mpath-boot`。
   - `BootCfg` 支持可选 `obfs_key: Option<ObfsKey>`：配置后 UDP 探测包与 TCP 鉴权包均经过 `mpath-obfs` 混淆。
   - 提供两套入口：`boot_client_over_ctl` / `boot_server_over_ctl`（`msync` 复用）以及面向常驻多会话守护进程的 `SharedBootPool`（复用共享 UDP 端口池、共享 TCP 监听器与缓存 `PubIpSnapshot`，避免后续 SSH 登录冷启动 STUN）。
   - 重构 `msync/src/bootstrap.rs` 为薄封装，确保 `msync` 既有测试零回归。

2. **扩展 `mpath-qio`（Datagram 通道 + `QioMpMux` 多会话复用器）**：
   - 将 `mpath-qio/Cargo.toml` 的 `libc` 依赖移至 `[target.'cfg(unix)'.dependencies]`，保证 Windows 目标编译无阻塞。
   - 在 `shard.rs` / `driver.rs` 为 `MpShardHandle` 增加 Datagram 发送与接收接口（不破坏现有流接口）。
   - 新增 `src/mux.rs` (`QioMpMux`)：
     - 单线程 `qio` Reactor 持有共享 UDP 端口池与共享 TCP 兜底监听器，维护 `ihash::HashMap<u64, MuxSession>`。
     - 入站 UDP 包经 `mpath-obfs::peek_session_id` O(1) 定位会话 -> `open_in_place` 验签解混淆 -> 若为 `PUNCH_MAGIC` 原路回混淆 `Pong`（支持客户端换 IP/端口 1-RTT 无 SSH 漫游）并绑定路径，否则直投对应 `MpSession`。
     - 共享 TCP 监听器接收连接后限时读取混淆 `Attach` 包，验签匹配后将 `ObfsLink<TcpLink>` 热加入对应 `MuxSession`。
     - 出站报文原地预留 `OBFS_HDR_LEN` 直接编码并 `seal_in_place`，复用 `sendmmsg`/`UDP_SEGMENT` 批量发送。

3. **跨平台加固 `mpath-ssh`**：
   - `config.rs` / `known_hosts.rs` 兼容 Windows `USERPROFILE`。
   - `agent.rs` 在 Windows 上支持 `\\.\pipe\openssh-ssh-agent` 命名管道（不可用时平稳回退私钥/密码）。

## 正确性测试要求

- `mpath-qio/tests/mux.rs`：单守护 3 路独立 UUID 会话共享端口并发 Datagram+Stream 传输；客户端切全新随机 UDP 端口 1-RTT 漫游重连；UDP 阻断切共享 TCP 端口热加路径；错 UUID/篡改包静音丢弃。
- `msync` 全量测试通过，验证 `mpath-boot` 提取零回归。

## 验收标准

- `./sh/clippy.sh` 零警告、`./test.sh` 全量通过。
