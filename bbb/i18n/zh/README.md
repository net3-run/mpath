# 跨平台多路径弱网终端

`bbb` 是跨平台弱网交互终端与单行命令执行工具，基于 [mpath-ssh](https://atomgit.com/net3/mpath/tree/main/mpath-ssh) 完成 SSH 控制面引导与自动拉起远端会话，通过 [mpath-boot](https://atomgit.com/net3/mpath/tree/main/mpath-boot) 同时尝试公网 IPv4 / IPv6、覆盖网及 LAN 四通道 UDP 打洞与共享 TCP 聚合，并由 [bbb-term](https://atomgit.com/net3/mpath/tree/main/bbb-term) 提供状态同步、光标样式透传及本地按键预测。

所有用户会话共享同一后台守护进程端口池，可在 Wi-Fi 与蜂窝网络切换或临时断网后自动重新打洞并恢复原有交互状态，无需退出当前远端终端或重载 `tmux`。

## 性能对比

${ ./bench/overview.md }

## 安装

两端同时运行 `bbb`；本仓库构建完成后可使用部署脚本按 `~/.config/action` 配置分发到各主机，或直接本地编译安装：

```bash
cargo build --release -p bbb
./bbb/deploy.js
```

## 使用

交互式登录与单行命令语法与 `ssh` 一致；遇到 TTY 与远端命令时按 `ssh` 约定自动分配或跳过 PTY：

```bash
# 交互式登录远程终端
bbb user@host

# 远程单行命令执行（不分配 PTY）
bbb user@host ls -la

# 强制分配 PTY 进入远程交互式程序
bbb -t user@host tmux attach

# 不经 SSH 直连已知守护端口与会话 UUID
bbb --direct 203.0.113.10:60000 --uuid 0123456789abcdef0123456789abcdef

# 重启远端守护进程（升级远端 bbb 后执行，让新二进制接管）
bbb --restart user@host

# 只重启本机守护进程
bbb --restart

# 查看本机 bbb 进程、连接与打洞状态
bbb --status

# 同时查看远端主机的状态（经 SSH 拉取一次快照）
bbb --status user@host

# 机器可读输出，便于脚本或监控采集
bbb --status --json
```

客户端与远端 `bbb` 引导协议不一致时，会在引导阶段直接报出版本不匹配，不会静默降级。升级两端二进制后，用 `bbb --restart user@host` 让远端守护进程换用新二进制。

重启会终止该守护进程上正在运行的会话。

### 状态查看与弱网恢复

`bbb --status` 读取每个 bbb 进程自己写入运行目录的版本化快照（默认 `<socket 目录>/bbb-stat/<pid>.stat`，每秒刷新一次，进程退出或失联 30 秒后自动清理），因此：

- 不需要新增 IPC 报文，`--status` 与正在运行的守护进程之间没有协议版本耦合；
- 守护进程假死或网络恢复之前，状态依然可读，正是最需要诊断的时候；
- 快照体积固定上限，路径表最多 32 条，不会因为路径数增长而线性膨胀。

输出分三段：`daemon`（监听端口、会话数、空闲退出策略）、`client`（对端、会话时长、阶段、rtt/丢包、累计收发、路径数）、`paths`（按 slot 列出 lane 类型、状态、rtt、丢包、窗口、在途、累计收发与本端/对端地址）。终端下按状态着色，非终端或 `--json` 时输出纯文本/JSON。

弱网漫游恢复（默认开启，无需配置）：客户端静默 600 ms 即判定失联，UDP 重新打洞 250 ms 后 TCP 直连并发加入竞速

1. 用最近一次已知候选地址重新打洞（UDP，2.5 秒预算）；
2. 同时直连对端共享 TCP 端口，先成功者胜出；
3. 以上都失败时**重新经 SSH 引导**：拉起远端 `--serve-session`，交换双方最新的打洞档案，由服务端向客户端的新地址重新打洞，并把新链路热加入**同一个** mpath 会话（uuid 不变，远端 PTY 与流状态全部保留）。

判断"失联"的依据是客户端**收到**的报文。为避免空闲会话被误判（例如 `bbb host sleep 60` 期间远端没有任何输出），守护进程会在空闲时每秒强制发一次状态同步（PTY）或一个 2 字节心跳（exec），并立即回应客户端的每次心跳；只有真正双向无声才会进入恢复流程。

第 3 步是恶劣网络下的关键：打洞地址一旦过期，只有 SSH 这条普通出站 TCP 还能重新协商候选地址；服务端对同 uuid 的 `CreateSession` 是幂等的，只重打洞、不重建会话。单次恢复尝试总预算 60 秒，失败后按 2/3/5/8/10 秒退避重试。

服务端会话已经不存在时（例如远端 `--timeout` 到期或守护进程被重启），重新引导会创建一个新会话，此时旧链路的 conv_id 不再匹配，恢复会失败；这是需要重新建立会话的场景，用 `bbb --restart user@host` 清理后重连即可。

诊断开关（正常使用不要设置）：`BBB_ROAM_TEST_SEC=<秒>` 强制在会话进行到该秒数时执行一次恢复，`BBB_ROAM_TEST_SSH_ONLY=1` 跳过前两步、只走 SSH 重新引导，用于在健康网络下验证第 3 步。

### 命令行参数

- `-t`, `--tty`：即使指定了远端命令也强制分配伪终端。
- `-T`, `--no-tty`：禁用伪终端分配（不可与 `-t` 混用）。
- `-p`, `--port <PORT>`：覆盖远端 SSH 端口。
- `-i`, `--identity <PATH>`：指定 SSH 私钥路径。
- `--ssh-host-key <POLICY>`：SSH 主机密钥校验策略，可选 `strict`、`accept-new`（默认）、`no`。
- `--remote-bin <BIN>`：远端通过 SSH 拉起的 `bbb` 可执行文件名，默认 `bbb`。
- `--predict <MODE>`：本地回显预测模式，可选 `adaptive`（默认）、`always`、`never`、`experimental`。
- `--ports <N>`：每个地址族并发绑定的 UDP 端口数，默认 `4`（范围 `1..=8`）。
- `--tcp-only`：禁用 UDP 打洞，直接使用共享 TCP 通道连接。
- `--timeout <SEC>`：零心跳与零数据包联系后回收远端会话 PTY 的超时秒数，默认 `86400`（`0` 表示不超时回收）。
- `--daemon-idle <SEC>`：会话数归零后后台守护进程退出并移除套接字的空闲秒数，默认 `60`（`0` 表示常驻）。
- `--sock <PATH>`：覆盖本地用户级守护进程 Unix 套接字路径。
- `--restart`：重启用户级守护进程；带 `[user@]host` 时经 SSH 重启该主机的守护进程，不带时重启本机。升级二进制后用它替换常驻进程。
- `--direct <ADDR>`：不经过 SSH，直接连接运行中守护进程的 UDP/TCP 端点。
- `--uuid <HEX>`：配合 `--direct` 使用的 32 位十六进制会话密钥。
- `--status`：输出本机 bbb 守护进程与会话状态；带 `[user@]host` 时经 SSH 一并输出远端状态。
- `--json`：以 JSON 输出 `--status` 结果，便于脚本处理。
- `--daemon`：显式以后台共享端口守护进程模式启动。
- `--serve-session`：经标准输入输出执行 `MPCTL1` 帧引导，将单次会话托管给用户级守护进程。

套接字目录会规范化后校验属主与 `0700` 权限，套接字本身为 `0600`；守护进程只接管命令行 `--sock` 与自身路径精确匹配、且对端已退出或未响应的陈旧套接字，不覆盖仍在运行的实例。

## 评测详情

${ ./bench/detail.md }
