# Issue 023: `bbb` 完整守护进程、客户端、SSH 启动、断网漫游与精确空闲退出

状态：Todo
优先级：P0
依赖：`022`

## 对标方案与设计

参考 `../mosh/src/frontend/{mosh-client.cc,mosh-server.cc,stmclient.cc}`，实现单服务多会话与抗弱网断线重连闭环：

1. **CLI 与多模式入口（`src/main.rs`, `src/cli.rs`）**：
   - `#[global_allocator] static ALLOC: rusty_alloc_api::RustyAlloc = rusty_alloc_api::RustyAlloc;`
   - 使用 `clap_args::parse!` 解析默认模式（与 `ssh` 一致：无命令且本地 stdin 为 TTY 进入交互式 PTY；带尾部命令 `bbb host ls -la` / `-T` / stdin 管道进入非交互 Exec；`-t` 强制分配 PTY）、`--serve-session`、`--daemon`、`--direct <ADDR>` + `--uuid <HEX>`，以及 `--predict`、`--ports`、`--tcp-conns`、`--tcp-only`、`--timeout`（默认 `86400s`，`0` 禁用）、`--daemon-idle`（默认 `60s`）、`--sock`、`-p`/`-i`/`--remote-bin`/`--ssh-host-key`。

2. **唯一常驻多会话服务（`src/daemon.rs`, `src/serve_session.rs`）**：
   - `bbb --serve-session` 通过 `MPCTL1` 读取 `BbbSetupReq`，拉起或复用每用户 `bbb --daemon`，注册会话并完成 `mpath-boot` 四通道并发打洞/TCP 兜底后立即退出（关闭 SSH）。
   - `bbb --daemon` 在单线程 `hio::Runtime` 上维护 `HioMpMux`、缓存 `PubIpService`、`hio::uds::UnixListener` 与 `HashMap<u64, DaemonSession>`：
     - 8 ms 合帧推送 `SspHost` 最新 `FrameDiff`；
     - **精确心跳与空闲裁决**：客户端每 `3s` 发心跳；只要持续收到心跳即算连接活跃，**永远不算空闲**；无包超过 `15s` 标记 `Disconnected` 暂停主动推帧、保留 PTY 等待漫游重连；无包持续超过 `--timeout` 才清理 PTY；所有会话结束（含 `exit`）后若 `0` 会话持续 `--daemon-idle` 自动删除 `daemon.sock` 并退出。

3. **客户端与断网自动重连（`src/client.rs`）**：
   - 启动生成 16 字节 `Uuid::new_v4().into_bytes()` 作为会话标识与 `ihash` 混淆 key。
   - SSH 启动数据面建联后立即断开 SSH；本地终端进入 raw 模式运行 `SspClient` + `PredictionEngine`，支持 `Ctrl-^ .` 立即断开。
   - 失联 > `2s` 顶栏显示断网计时；失联 > `4s` 自动重建本地双栈 UDP socket 热加至 `HioMpConn` 并向全部已知服务端地址（公网 v4/v6、覆盖网）发送混淆 `PunchPacket::Ping`；失联 > `6s` 自动拨号服务端共享 TCP 端口热加 `ObfsLink<TcpLink>`；收到回复立即消除提示无缝恢复。

## 正确性测试要求

- `bbb/tests/e2e.rs`：
  1. 单守护进程同时服务 3 个不同 UUID 会话（共享 UDP 端口、隔离 PTY 环境）。
  2. 心跳保活验证：有心跳无键盘操作超 `--timeout` 仍存活；断心跳超 `--timeout` 精确回收 PTY；全部会话结束后超 `--daemon-idle` 守护进程自动退出并清理 socket。
  3. 断网漫游：客户端切换全新随机 UDP 端口后 1-RTT 恢复通讯且 shell 上下文保留。
  4. UDP 阻断自动切共享 TCP 兜底。
  5. 15% 丢包 + 150ms 延迟下 SSP 收敛、预测回显确认/回滚、无队头阻塞（大输出中 `Ctrl-C` 快速生效）。
  6. 嵌入式纯 Rust SSH server 端到端启动测试（验证 SSH 启动后断开 SSH，终端继续正常工作）。
  7. 类 `ssh` 一行式 Exec 与 `-t`/`-T` 模式测试（`bbb host ls`、独立 stdout/stderr 二进制透传、stdin 管道 EOF、精确退出码传播、`bbb -t` 强制 PTY 执行）。

## 验收标准

- `./sh/clippy.sh` 零警告、`./test.sh` 全量通过。
