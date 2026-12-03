# Issue 036: `bbb` UDS 鉴权防提权、`pidfd` 无 TOCTOU、亚 500ms 无限漫游、全异步防卡死与多客户端 Reattach

状态：进行中（除 Windows ConPTY 全异步外已完成）
优先级：P0
依赖：`033`、`035`
正交修改范围：`bbb/`

## 竞品与学术论文对标

- 竞品：`../mosh`（低延迟本地回显 + UDP 漫游恢复）、`tmux`（`SO_PEERCRED` UDS 鉴权、会话管理 `list`/`attach`/`kill` 与强制全屏重绘）、OpenSSH `ControlMaster`、Windows ConPTY OVERLAPPED IOCP。
- 系统原语：Linux `SO_PEERCRED` / macOS `getpeereid`、Linux `pidfd_open` + `pidfd_send_signal`、`/home/winix/rs/io/hio` 的 `hio::watch::{wait_raw_fd, wait_proc_exit}` 与 `hio_win` OVERLAPPED/IOCP 管道。

## 问题剖析与 SOTA 优化方案

### 1. `[P0]` 多用户本地提权 / 命令执行漏洞与 PID 复用 `SIGKILL` TOCTOU

- **现状与剖析**：
  1. `bbb/src/ipc.rs:289-328`：无 `XDG_RUNTIME_DIR` 时落盘至可预测路径 `/tmp/bbb-{uid}/daemon-p2.sock`；`prepare_sock_dir` 先 `create_dir_all` 后 `let _ = set_permissions(0o700)` 静默忽略错误且**不检查是否 symlink、不校属主 UID**，可被同机其他用户预建 `0777` 目录或 symlink 劫持。
  2. `daemon.rs:110-111, 191, 283-326`：创建的 `.sock` 遵循进程 `umask`（通常 `0755`），且 `handle_ipc_conn` **零 `SO_PEERCRED`/`getpeereid` 鉴权**！任意本地用户发一条 `IpcReq::CreateSession { mode: Exec { cmd_li } }` 即可以受害者 UID 执行任意 shell 命令！且未先持 `.lock` 文件锁即 `remove_file(&sock_path)`，重复 `--daemon` 可误删活实例 socket。
  3. `ipc.rs:574-697`：`cmd_is_daemon` 用 `cmd.contains(sock)` 会误匹配 `/tmp/bbb.sock2` 或无关 `grep` 进程且未验证进程 UID；`stop_daemon` 先未校验 `pid_is_daemon` 即 `SIGTERM`，等待 1.5s 后升级 `SIGKILL` 也无二次验证（PID 复用 TOCTOU）；`ps` 命令在 Core 0 上同步执行阻塞全部并发会话。
- **SOTA 方案**：
  - `prepare_sock_dir` 使用 `DirBuilderExt::mode(0o700)` 创建并用 `symlink_metadata` 强制校验：非 symlink、`st_uid == geteuid()`、`mode & 0o077 == 0`；启动前独占锁 `.lock` 文件，绑定 UDS 后立刻 `set_permissions(sock_path, 0o600)`；在 `handle_ipc_conn` 首步经 `SO_PEERCRED`/`getpeereid` 拦截异 UID 客户端。
  - Linux 上直接异步读取 `/proc/{pid}/{cmdline,status}` 按 `\0` 参数边界精确校验 UID + `--daemon` + 相邻 `--sock <exact>`，并用 **`pidfd_open` + `pidfd_send_signal`** 根除 `SIGTERM -> SIGKILL` 窗口期 TOCTOU；macOS 等非 Linux 每次发信号前在后台任务重验 `pid_is_daemon`。

### 2. `[P0]` Windows 永久 Resize 风暴 Bug

- **现状**：`bbb/src/tty.rs:169-194` 检测到 `(cur.col, cur.row) != (last.col, last.row)` 发送 `Resize` 后**漏写 `last = cur;`**！Windows 用户调整窗口一次后每 150 ms 无限喷发 `Resize` 触发远端连续全屏重绘。
- **方案**：立即补齐 `last = cur;` 并迁移至 Console Input `WINDOW_BUFFER_SIZE_EVENT` 事件驱动。

### 3. `[P0]` 4.0–7.8s 慢漫游切网压降至 `< 500 ms` 并彻底修复 `PATH_MAX = 32` 永久瘫痪

- **现状与剖析**：
  - `bbb/src/client.rs:56-59, 536-594, 804-886, 946-974`：前 `2s (BANNER_AFTER)` + `2s (ROAM_FIRST_WAIT)` = **4s 零动作**；随后串行跑 `roam_obfs_udp (800ms)` 再 `dial_mux_tcp_any (1800ms)`；`roam_done_rx` 收到完成却**不主动发 SSP 心跳 datagram**，导致服务端最长干等 `3s` 心跳；`SIGCONT` 休眠唤醒不触发网络探测。
  - 默认 24h 会话因 `033` 修复前 `add_punched_path` 在 `PATH_MAX = 32` 满后返回 `NoPath` 并泄漏 fd/task，移动漫游十余次即永久断连。
- **SOTA 方案**：
  - 将静默探测与 UI 横幅解耦：横幅保持 2s，但 **`silence >= max(3 * srtt, 600ms)` 立即后台漫游**（UDP 0ms 起跑，250ms 未通并发对冲 TCP）；`SIGCONT` 醒来立刻发心跳并在 300ms 无响应时立即触发漫游。
  - `roam_done_rx` 带 `recovered: bool` 回调成功后立刻推送 1 帧 SSP 心跳激活新路径；消费 `033` 死路径淘汰能力消除 `PATH_MAX` 上限；支持按需接入 `netmon` 实现网卡变化 `< 100ms` 主动重连。

### 4. `[P1]` Core 0 同步阻塞、`exec` 无界队列 OOM、250ms 固定轮询耗电与每按键零拷贝

- **Core 0 去阻塞与队列封顶**：
  - `client.rs:757, 1071, 1206` 的同步 `stdout`/`stderr` `write_all` 在终端 `Ctrl-S` 或管道满时冻结心跳导致远端掉线 -> 改用 `hio::watch::wait_raw_fd(Write)` 异步队列（PTY 模式合并丢旧仅刷最新 diff）。
  - `daemon.rs:720-825` `buffered_li` 与 `pty/unix.rs:155`、`exec.rs:285` `tx_queue` 增加 `4 MiB` 字节上限，触顶暂停读管道对子进程施加内核背压，防全机 daemon OOM。
  - `daemon.rs:732-737` `run_exec_session` 消除建连前每次 stdout 事件都卡 `5ms` 的 `wait_established` 轮询，改用非阻塞 `is_established()` 检查 + `select` 监听握手通知。
- **零唤醒 & 零拷贝按键路径**：
  - `client.rs:827, 1114-1145` 删除 `250ms` 固定周期唤醒，精准对齐 `min(next_hb, next_ack, next_resend, next_banner_or_roam)`（空闲期 3s 醒一次，省电 **12×**）。
  - `client.rs:888` 接入 `memchr(0x1E, &raw_bytes)`：99.99% 无转义按键直接借用切片零分配；`pty/unix.rs:256`、`exec.rs:443` 改用 `BytesMut` 直读 + `split().freeze()` 消栈拷贝；复用 `reply` 与 `overlay_view` 避免每次 overlay 整屏克隆。

### 5. `[P1]` Windows ConPTY / Exec / IPC 全异步对等（零 OS 线程、零 4s 冻结、防注入）

- **现状**：`bbb/src/pty/win.rs` 每会话起 2 条 OS 线程且 Core 0 阻塞 `WriteFile`，`Drop`/`terminate` `join()` 最高卡死全机 daemon **4 秒**；`exec.rs`（Windows）每会话 4 线程；PowerShell 命令行仅转义 `"`（有 `` ` ``/`$` 注入风险）且未设 `TERM=xterm-256color`/`COLORTERM=truecolor`；`ipc.rs` 每次探活 fork `tasklist`/`taskkill`。
- **SOTA 方案**：
  - 基于 `/home/winix/rs/io/hio/hio_win` 已有原语切换为 `CreateNamedPipeW(FILE_FLAG_OVERLAPPED)` + `hio_win` 异步读写 + `wait_proc_exit`，实现 Windows **0 辅助 OS 线程**与即时非阻塞关闭。
  - PowerShell 改用 `-EncodedCommand`（Base64 UTF-16LE）消除命令注入，构造包含 `TERM`/`COLORTERM` 的环境块；`ipc.rs` 改为直接调用 `OpenProcess`/`QueryFullProcessImageNameW`/`TerminateProcess`。

### 6. `[P1/P2]` 会话 Detach / Reattach、死代码清理与 `skill/rust.md` 规范对齐

- **Detach / Reattach**：`DaemonState` 维护可命名会话注册表，扩展 `IpcReq::{ListSession, AttachSession, KillSession}`，支持 `Ctrl-^ .` 或意外断网后恢复/抢占接管既有 PTY，并联动 `SspHost::force_full_sync()` 即时下发完整当前画面。
- **清理与拆分**：删除死字段 `CliMode::Daemon::heartbeat_sec` / `Direct::timeout_sec`；合并 `shell_quote_remote_bin`、非阻塞写队列 `fd_io.rs`、`if pty_done`/`if stdin_done` `pending()` 重复分支（-110 行）；移除 `bbb/Cargo.toml` 重复旧版 `aes-gcm 0.10.3`（协同 `031`/`037`）；将 `client.rs` (1268 L) 与 `daemon.rs` (883 L) 拆分为模块目录；收紧 251 处 `pub`（隐藏 `connect_direct_test_conn`/`roam_client_new_udp` 等测试辅助）；将 `error.rs:40-47` 4 个裸 `String` 错误枚举细化；清理英文复数命名；`bbb/bench/main.rs` 报表改用 `sonic-rs`。

## 正确性与性能验收

- **正确性测试**：
  1. UDS 安全测试：socket `0o600` 权限、预建异属主/symlink 目录拒绝、异 UID 连接鉴权拒绝、`cmd_is_daemon` 拒绝前缀碰撞、双 `--daemon` `.lock` 保护、Linux `pidfd` 安全终止测试。
  2. NAT 端到端漫游：模拟 IP+Port 双变更恢复耗时 **`< 500 ms`**；连续漫游 **40 次**（超 `PATH_MAX=32`）全部成功且打开 fd 数无泄漏；Windows Resize 后零循环风暴。
  3. 会话 Detach 后经 `AttachSession` 完整接管存活 PTY 且终端内容逐格恢复；`exec` 下下游 `Ctrl-S`/满管阻塞不影响 daemon 心跳与兄弟会话；Windows 卡死子进程退出 `< 100 ms`。
- **性能基准**：
  - 客户端空闲唤醒次数降 **12×**（健康空闲 `<= 1 次 / 3s`）；每按键路径零额外堆分配。

## 代码规范与工程门禁

- 严格遵守 `clippy.toml` 与 `./skill/rust.md`，验证 `./sh/clippy.sh` 0 警告、`./test.sh` 全绿、`cargo shear` 无未用依赖。

## 本轮进展（2026-11-29）

- 安全：`prepare_sock_dir` 校验非 symlink / 属主 / `0700`，套接字 `0600`；UDS 首包前按 `SO_PEERCRED`（Linux）/ `getpeereid`（macOS）拒绝异 UID；`--sock` 精确参数边界匹配并去引号；删除陈旧 socket 前先探测存活实例；退出时按 socket `dev+ino` 校验，避免晚退出误删新 daemon 的套接字。
- TOCTOU：Linux 先 `pidfd_open` 钉住进程再校验 `/proc/{pid}/{status,cmdline}`，信号经 `pidfd_send_signal` 投递，内核不支持时回退 `/proc` 复验；macOS 每次发信号前在 `spawn_blocking` 复验 `ps -ww`（禁用列截断，避免 `--sock` 被截掉），并强制要求 `--daemon` + `--sock <exact>` 同时命中。
- 漫游：静默 `max(3*srtt, 600ms)` 即后台 UDP 起跑，250 ms 后 TCP 对冲；SSH 重引导成功立即推 1 帧 SSP 心跳；`SIGCONT` 唤醒 300 ms 探测；30 次以上漫游依赖 `033` 死路径淘汰（无 `PATH_MAX` 上限）。
- 零唤醒 / 零拷贝：客户端空闲睡眠精确对齐 `min(hb, ack, resend, roam)`（健康空闲 3 s 一次，无 250 ms 轮询）；`memchr(0x1E)` 无转义按键直接借用 stdin 切片；overlay 复用 scratch `overlay_view`；PTY/exec 读路径 `BytesMut::split().freeze()` 消除栈拷贝。
- 有界背压：PTY 按键队列、exec stdin 队列、daemon 出站队列各 4 MiB 上限；daemon 触顶暂停读 fd（内核反压子进程），PTY 触顶驱逐最旧按键以保留最新输入。
- 会话管理：`IpcReq::{ListSession,AttachSession,KillSession}` + `bbb --ls/--attach/--kill`；`--attach` 复用存活 PTY 并 `force_full_sync()` 逐格重放画面；注册表上限 256。
- Windows：`ipc` 改 `OpenProcess`/`TerminateProcess`；PowerShell 改 `-EncodedCommand`；ConPTY 环境块注入 `TERM`/`COLORTERM`；`terminate` 先断接收端再 join，消除 4 s 冻结。
- 工程：`bbb/src` 拆为 `client/ daemon/ ipc/ pty/unix/` 模块目录（全部 < 600 行）；`tests/e2e.rs` 拆为 `tests/e2e/{common,daemon,roam,ssh,cli}.rs`；bench 报表改用 `sonic-rs`；删除死字段 `heartbeat_sec`/`timeout_sec`，合并 3 处 `shell_quote_*` 重复实现。
- 验证：`cargo fmt --check`、`clippy -D warnings -W absolute_paths`、`cargo nextest run -p bbb -p bbb-term`（112 passed）、`cargo check --bench bbb_bench`、`cargo shear -p bbb` 全绿。
- 剩余：Windows ConPTY 仍为 2 条辅助线程 + 阻塞 `WriteFile`（未切 `FILE_FLAG_OVERLAPPED`/IOCP）；本机 `cargo check --target x86_64-pc-windows-{msvc,gnu}` 被外部 crate 阻塞（`aegis` C 交叉编译、`mpath-ssh/src/agent.rs` Windows 分支 `Result`/`Error` 未导入），需在 Windows 工具链机器复核。

## loop round 7（子代理 r7-mock-dedup，2026-11-29）

- **Mock SSH 去重**：`bbb/tests/e2e/ssh.rs` 改用 `mpath_ssh::test_util::{MockSshServer, MockIdentity}`，删除内联 `MockSshBuf`/`MockReader`/`MockGcm`/`derive_kex` 与 `ChannelCtl`（约 410 行），仍验证客户端公钥匹配、SSH 控制通道关闭后 PTY 经多路径继续。`mpath-ssh` 新增 `MockIdentity`（确定性 Ed25519 身份 + OpenSSH PEM），bbb/msync 不再声明 `ssh-key`/`x25519-dalek`/`sha2`/`signature`/`ssh-encoding` dev-deps。
- **exec 拆分**：`bbb/src/exec.rs`（606 行）拆为 `exec/{mod,unix,win}.rs`（73/347/204 行），共享事件类型与 spawn 分派，平台传输独立；`bbb/src` 现无 >600 行文件。
- **bench**：`bbb/bench/base.rs` 改用 `AeadInOut::{encrypt,decrypt}_inout_detached` 与 `(&[0x11u8; 12]).into()`，消除 aes-gcm 0.11 弃用警告；`bbb` 显式声明 `hio` 的 `fs` feature，使 `-p bbb` 独立构建不再依赖工作区 feature 合并。`cargo bench -p bbb --bench bbb_bench -- --quick` 实跑通过：vt_parse 476 MiB/s、diff 24.6 µs、diff_apply 34.8 µs、4 会话 23.4 Kpps、漫游切换 370.6 µs。
- **sonic-rs 保留为正式依赖**：`src/attach.rs` 的 `--ls --json` 真实使用，并非仅 bench；因此不迁入 dev-dependencies。
- **Windows 审计**：安装 `x86_64-pc-windows-gnu` 目标并以 `x86_64-w64-mingw32-gcc` 通过 `clippy -p bbb --lib --target x86_64-pc-windows-gnu --no-deps -D warnings -W clippy::absolute_paths`；修正 Windows 分支 4 处未用导入、2 处 dead code（`PidHandle::sock_path`、`pid_is_daemon` 按 `cfg(unix)` 门控）与 8 处缺失 `SAFETY` 注释的 `unsafe` 块。`x86_64-pc-windows-msvc` 仍被 `aegis` C 交叉编译阻塞（缺 MSVC SDK 头），gnu 目标已覆盖 Rust 代码路径；`mpath-ssh/src/agent.rs` 的 Windows 分支仍有一处 `useless_conversion`（本轮文件所有权外）。
- **门禁**：`cargo fmt --check`、clippy（all-targets/all-features）、`nextest -p bbb -p msync -p mpath-ssh` 151/151、`cargo shear` 干净。
