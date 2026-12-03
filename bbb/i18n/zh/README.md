# 跨平台多路径弱网终端

`bbb` 是跨平台弱网交互终端与单行命令执行工具。它用 [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) 完成 SSH 控制面引导并自动拉起远端会话，通过 [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) 同时尝试公网 IPv4 / IPv6、覆盖网与 LAN 四通道 UDP 打洞及共享 TCP 聚合，由 [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) 提供状态同步、光标样式透传和本地按键预测。

所有会话共享同一后台守护进程端口池。Wi-Fi 与蜂窝网络切换或临时断网后自动重新打洞并恢复原会话，无需退出远端终端或重载 `tmux`。

## 性能对比

${ ./bench/overview.md }

## 安装

两端同时运行 `bbb`。可在本仓库构建后按 `~/.config/action` 配置分发，或直接本地编译：

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## 使用

交互式登录与单行命令的语法和 `ssh` 一致；遇到 TTY 与远端命令时按 SSH 约定自动分配或跳过 PTY。

```bash
# 交互式登录远程终端
bbb user@host

# 远程单行命令执行（不分配 PTY）
bbb user@host ls -la

# 强制分配 PTY 进入远程交互式程序
bbb -t user@host tmux attach

# 不经 SSH 直连已知守护端口与会话 UUID
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# 重启远端守护进程（升级远端 bbb 后执行）
bbb --restart user@host

# 只重启本机守护进程
bbb --restart

# 查看本机 bbb 进程、连接与打洞状态
bbb --status

# 同时查看远端主机状态（经 SSH 拉取一次快照）
bbb --status user@host

# 机器可读输出
bbb --status --json
```

客户端与远端 `bbb` 的引导协议不一致时，会在引导阶段直接报出版本不匹配，不会静默降级。升级两端二进制后，用 `bbb --restart user@host` 让远端守护进程换用新二进制；重启会终止该守护进程上正在运行的会话。

### 命令行参数

- `-t`, `--tty`：即使指定了远端命令也强制分配伪终端。
- `-T`, `--no-tty`：禁用伪终端分配，不可与 `-t` 混用。
- `-p`, `--port <PORT>`：覆盖远端 SSH 端口。
- `-i`, `--identity <PATH>`：指定 SSH 私钥路径。
- `--ssh-host-key <POLICY>`：SSH 主机密钥策略，可选 `strict`、`accept-new`（默认）、`no`。
- `--remote-bin <BIN>`：远端通过 SSH 拉起的 `bbb` 可执行文件名，默认 `bbb`。
- `--predict <MODE>`：本地回显预测，可选 `always`（默认）、`adaptive`、`never`、`experimental`。
- `--ports <N>`：每个地址族并发绑定的 UDP 端口数，范围 `1..=8`，默认 `4`。
- `--tcp-only`：禁用 UDP 打洞，直接使用共享 TCP 通道。
- `--timeout <SEC>`：零心跳与零数据包联系后回收远端会话 PTY 的秒数，默认 `86400`，`0` 不回收。
- `--daemon-idle <SEC>`：会话数归零后守护进程退出并移除套接字的秒数，默认 `60`，`0` 常驻。
- `--sock <PATH>`：覆盖本地用户级守护进程的 Unix 套接字路径。
- `--restart`：重启用户级守护进程；带 `[user@]host` 时经 SSH 重启该主机，不带时重启本机。
- `--direct <ADDR>`：不经 SSH，直接连接运行中守护进程的 UDP/TCP 端点。
- `--uuid <HEX>`：配合 `--direct` 使用的 32 位十六进制会话密钥。
- `--status`：输出本机守护进程与会话状态；带 `[user@]host` 时一并输出远端状态。
- `--json`：以 JSON 输出 `--status` 或 `--ls` 结果。
- `--daemon`：显式以后台共享端口守护进程模式启动。
- `--serve-session`：经标准输入输出执行 `MPCTL1` 帧引导，把单次会话托管给用户级守护进程。
- `--ls`：列出本机用户级守护进程中的存活会话。
- `--attach <ID>`：重新接入本机存活会话的 PTY，并从帧 0 全屏同步画面；TTY 中可用 `Ctrl-^ d` 保留远端会话并分离，`Ctrl-^ .` 断开。
- `--kill <ID>`：终止指定 32 位十六进制会话 ID 的存活会话。

### 状态查看

`bbb --status` 读取每个进程写入运行目录的版本化快照，默认 `<socket 目录>/bbb-stat/<pid>.stat`，每秒刷新，进程退出或失联 30 秒后清理。因此：

- `--status` 与守护进程之间没有新增 IPC 报文，也就不存在协议版本耦合；
- 守护进程假死或网络恢复之前仍可读取状态；
- 快照体积有固定上限，路径表最多 32 条，不随路径数线性膨胀。

输出分三段：`daemon` 列出监听端口、会话数与空闲退出策略；`client` 列出对端、会话时长、阶段、rtt/丢包、累计收发与路径数；`paths` 按 slot 列出 lane 类型、状态、rtt、丢包、窗口、在途、累计收发及本端/对端地址。终端下按状态着色，非终端或 `--json` 时输出纯文本或 JSON。

### 弱网恢复

恢复默认开启，无需配置。客户端静默 600 ms 即判定失联，按以下顺序恢复：

1. 用最近一次已知候选地址重新打洞（UDP，2.5 秒预算）；
2. 同时直连对端共享 TCP 端口，先成功者胜出；
3. 都失败时重新经 SSH 引导：拉起远端 `--serve-session`，交换双方最新打洞档案，由服务端向客户端新地址重新打洞，并把新链路热加入同一个 mpath 会话（uuid 不变，远端 PTY 与流状态保留）。

判断失联的依据是客户端收到的报文。为避免空闲会话被误判，守护进程在空闲时每秒强制发送一次状态同步（PTY）或 2 字节心跳（exec），并立即回应客户端每次心跳；只有真正双向无声才进入恢复。第 3 步依赖 SSH 这条普通出站 TCP 重新协商候选地址，服务端对同 uuid 的 `CreateSession` 幂等，只重打洞、不重建会话。单次恢复总预算 60 秒，失败后按 2/3/5/8/10 秒退避重试。

服务端会话已不存在时（例如远端 `--timeout` 到期或守护进程重启），重新引导会创建新会话，旧链路的 `conv_id` 不再匹配，恢复失败；此时用 `bbb --restart user@host` 清理后重连。

诊断开关（正常使用不要设置）：`BBB_ROAM_TEST_SEC=<秒>` 在会话进行到该秒数时强制执行一次恢复；`BBB_ROAM_TEST_SSH_ONLY=1` 跳过前两步，只走 SSH 重新引导。

### 守护进程与安全

- 套接字目录规范化后校验属主与 `0700` 权限，套接字本身为 `0600`。
- 首包前按 `SO_PEERCRED`（Linux）/ `getpeereid`（macOS）拦截异 UID 客户端。
- 守护进程只接管命令行 `--sock` 与自身路径精确匹配、且对端已退出或未响应的陈旧套接字。
- Linux 用 `pidfd_open` + `pidfd_send_signal`，其余 Unix 在后台重验身份，消除 PID 复用带来的 TOCTOU。
- PTY 输入、exec stdin（Unix）与守护进程输出队列均设 4 MiB 背压上限，避免阻塞或拖垮整机。

## 性能评测明细

${ ./bench/detail.md }
