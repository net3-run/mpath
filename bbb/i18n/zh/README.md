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
```

客户端与远端 `bbb` 引导协议不一致时，会在引导阶段直接报出版本不匹配，不会静默降级。升级两端二进制后，用 `bbb --restart user@host` 让远端守护进程换用新二进制。

重启会终止该守护进程上正在运行的会话。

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
- `--daemon`：显式以后台共享端口守护进程模式启动。
- `--serve-session`：经标准输入输出执行 `MPCTL1` 帧引导，将单次会话托管给用户级守护进程。

## 评测详情

${ ./bench/detail.md }
