# 多路径多载体传输架构

`mpath` 是面向高延迟、高丢包与弱算力跨平台节点的独立多路径传输协议栈，采用 `hio` 完成式/就绪式统一异步驱动与零拷贝缓冲池，将控制面建联、NAT 穿透打洞、多载体收发与按流拥塞控制解耦为可插拔 crate 族。

## 模块边界与依赖拓扑

```mermaid
flowchart TD
  App["上层应用或虚拟网络"] --> Boot["mpath-boot (双栈 4 通道打洞、STUN、TCP 同时打开与复用引导)"]
  Msync["msync (多路径增量同步引擎与命令行)"] --> Boot
  Bbb["bbb (跨平台多路径弱网终端、本地预测与无感知重连)"] --> Boot
  Bbb --> BbbTerm["bbb-term (纯状态机 VT 解析、差异同步与本地预测)"]
  Boot --> Hio["mpath-hio (hio 零拷贝运行时、UDP/TCP 载体与装配层)"]
  Boot --> Obfs["mpath-obfs (基于 ihash 的流混淆与 O(1) 会话解复用)"]
  Boot --> Punch["mpath-punch (双栈打洞策略、DualStackProfile 与协调器)"]
  Boot --> PubIp["mpath-pubip (双栈公网探测、BT IPv6 DHT 与网络监听)"]
  Boot --> Ssh["mpath-ssh (原生 hio SSHv2 控制通道)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (多源 DoH 解析与防投毒过滤)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O 多路径状态机)"]
  Hio --> Ctl["mpath-ctl (控制引导与统一信令)"]
  Hio --> Punch
  Hio --> Link["mpath-link (链路地址与 AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion 与多策略静态枚举)"]

  Sim["mpath-sim (publish=false 离散网络仿真与复用中继)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## 控制层协调与打洞流程

`mpath-ctl` 仅依赖 `mpath-codec` 与 `thiserror`，不耦合 NAT 分类、打洞策略或数据面。各类信令通过统一消息信封 `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` 隔离路由空间：

- `0x0000..=0x00FF`：会话初始化与多路径元信息协商
- `0x0100..=0x01FF`：打洞能力画像交换与双端防撞协调
- `0x0200..=0x02FF`：Cone UDP 多端口协同打洞信令
- `0x0300..=0x03FF`：对称 NAT 端口预测与扫频打洞信令
- `0x0400..=0x04FF`：TCP 同时打开协调信令
- `0x8000..=0xFFFF`：上层业务自定义控制扩展

```mermaid
sequenceDiagram
  participant A as 节点 A (mpath-hio / 仿真)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as 节点 B

  A->>Ctl: 建联控制通道 (SSH stdio / 中继 / 直连)
  Ctl-->>B: 建立双向可靠控制通道
  Note over A,B: 保底路径就绪，可通过 RelayLink 零等待建会话

  par 阶段一：画像交换与角色裁决 (0x0100)
    A->>B: PunchProfile (NatType, 候选地址, local_nonce)
    B->>A: PunchProfile (NatType, 候选地址, remote_nonce)
  end
  Note over A,B: 双方同时发起打洞时按 local_nonce > remote_nonce 无状态打破防撞僵局

  alt 直连条件满足
    Note over A,B: 按 9x9 NAT 矩阵选择策略 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate 协同定时信令
    B-->>A: PunchStrategy::respond 响应并绑定本地套接字
    A<-->B: 同句柄并发探测与 PunchPacket 校验
    Note over A,B: 零 fd 切换移交 Vec<PunchedPath> 至 mpath-core 多路径聚合
  else 对称墙阻断或路径超时退避
    Note over A,B: 进入退避与黑名单保护，保留 RelayLink 兜底通路
  end
```

## 异步与零拷贝设计

- 完成式所有权传递：`AsyncLink<B: OwnedBuf>` 通过 `send_to(dst, buf)` 与 `recv_from(buf)` 原路归还缓冲所有权，配合 `SlabPage` 与 `LocalSlabPool` 实现稳态零堆分配，在 Linux 自动启用 `UDP_SEGMENT` 批发，在 Windows 与 macOS 无缝运行。
- 控制面与数据面解耦：`ControlBootstrap` 与 `ControlChannel` 仅负责初始信令建联与无耦合消息分发，适配 SSH stdio、中继、自定义传输或直连引导。
- 对称可插拔打洞：`PunchStrategy<B, H>` 统一封装主动端 `initiate` 与被动端 `respond`，Cone、Sym（含 EasyTier 84/25 socket 阵列与全周期 LCG 端口喷射）与 TCP 同时打开策略均合入 `mpath-punch`；`DualStackProfile` 同时并发竞争公网 IPv4、公网 IPv6、覆盖网/内网 IPv4（Tailscale / LAN）与覆盖网 IPv6 四条独立通道，首条命中即建立会话，其余通道通过 `HioMpPathAdder` 在线热聚合；路径 MTU 采用 IPv4 `1340->1472 B` 与 IPv6/覆盖网 `1200->1452 B` 族区分探测，结合 `dont_frag_ok` 防护、`EMSGSIZE` 零 RTT 缩窄上界与混合流黑洞检测按需降档重探。
- 异步无阻塞多路径与按流拥塞调度：每条阻塞路径由独立 TX 任务异步排空，消除慢路径队头阻塞；`StreamClass` 为高吞吐与点播流分配 `Highspeed`（延迟梯度与随机丢包解耦、trTCM 限速自适应解锁重探），为后台同步流分配 `Smooth`，并配合 ECF/BLEST 异构 RTT 调度避免公网与低延迟隧道混跑触发重排阻塞；声明 `RELIABLE_STREAM` 的 TCP 子路径跳过包级重传与二次拥塞控制。

## 网络仿真选型与内置框架

Rust 常见网络仿真方案对比如下：

| 方案                     | 运行机制                                          | 适用层级                      | 与 `hio` 及传输状态机契合度                                                  |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | 确定性虚拟时钟与可组合队列                        | UDP / QUIC 协议栈             | 思路最接近，但不原生适配 `AsyncLink<OwnedBuf>` 与多路径 NAT 矩阵             |
| `turmoil`                | 拦截 `tokio::net` 注入延迟与丢包                  | Tokio 分布式服务              | 绑定 `tokio`，不适用于 sans-I/O 与 `hio`                                     |
| `madsim`                 | 替换 Tokio 运行时并劫持时钟与随机源               | Tokio 集群确定性测试          | 强绑定 `tokio`，引入重度运行时耦合                                           |
| `Linkem`                 | Linux `netns` 与内核 `netem` 虚拟网卡             | Linux 真实二进制黑盒压测      | 依赖 Linux root 权限，无法在 macOS 本地毫秒级复现                            |
| [mpath-sim](./mpath-sim) | 确定性离散事件时钟、`LinkProfile` 与 9 态虚拟 NAT | 协议内核、打洞机与 `hio` 驱动 | 零外部运行时依赖，支持 10s 内毫秒级复现广域网丢包、ISP 令牌桶限速与 NAT 打洞 |

仿真包在 `Cargo.toml` 中设置 `publish = false`，问题优先在 [mpath-sim](./mpath-sim) 中离线复现与修复，再做多机公网实测。

## 模块清单

工作区包含 17 个高内聚包，全量启用零 `Arc` / `Mutex` / 原子变量与全 `ihash` 静态门禁：

### 基础接口与协议层

- [mpath-codec](./mpath-codec)：二进制编解码器，定义 `Reader`、`Writer`、`Encode` 与 `Decode`。
- [mpath-link](./mpath-link)：无运行时耦合的链路地址与能力位模型，定义零拷贝异步 `AsyncLink<B: OwnedBuf>`。
- [mpath-ctl](./mpath-ctl)：解耦的控制面建联与信令通道抽象，定义 `ControlBootstrap`、`ControlChannel`、`PeerEndpoint` 与分域 `ControlMsg`。
- [mpath-doh](./mpath-doh)：基于 `hio` 的多源 RFC 8484 DoH 解析器，内置国内外引导 IP 白名单、对冲竞速与投毒过滤。
- [mpath-nat](./mpath-nat)：9 态 `NatType` 模型、RFC 5389 STUN 编解码、`NatClassifier` 与 NAT-PMP（RFC 6886）/ PCP（RFC 6887）无状态编解码。
- [mpath-pubip](./mpath-pubip)：双栈公网 IPv4 / IPv6 探测、覆盖网（Tailscale/WireGuard）地址分轨提取、BT IPv6 Mainline DHT（BEP 32 / BEP 42）与高校镜像冷启动、跨平台断线事件监听及跨核 SPSC 缓存。
- [mpath-obfs](./mpath-obfs)：支持极速 `ihash` 混淆头（20 字节）与单遍硬件 `AES-128/256-GCM` / `AEGIS-128L` AEAD（32 字节），结合 `O(1)` 会话解复用与 `2048` 位滑窗防重放。

### 拥塞控制、内核、打洞与运行时层

- [mpath-cc](./mpath-cc)：多策略静态枚举拥塞控制引擎（`Congestion` 提升共享 `CoreState`，涵盖 `Highspeed`、`Smooth`、`Balanced`、`Fixed` 策略及热切换）。
- [mpath-core](./mpath-core)：纯 sans-I/O 多路径 ARQ 状态机，提供独立包号空间、`FlightRing` 定长环形在途追踪、滑动位图 `RecvBitmap`、跨路径 64-bit `SNACK`、`ACK_FREQUENCY` 降频、`SkipSeq` 退休、`RELIABLE_STREAM` 旁路、微冗余尾包克隆与 `on_datagram_bytes` 零拷贝接收路径。
- [mpath-punch](./mpath-punch)：双栈并发打洞协调与多策略实现，内置 `DualStackProfile`、`PunchCoordinator` 以及 Cone UDP（`0x0200`）、对称 NAT 预测扫频（`0x0300`）、TCP 同时打开（`0x0400`）策略。
- [mpath-hio](./mpath-hio)：基于 `hio` 的单核零拷贝异步运行时与传输载体，提供 `SlabPage`、`LocalSlabPool`、批量收发与 `UDP_SEGMENT` / `ECN_ECT0` 卸载、4 级位图 `MuxTimerWheel`、`HioUdpLink`、`TcpLink` / `TcpListener`、`HioPunchHost`、`HioMpMux`、`HioMpPathAdder` 动态热加路径及死路径槽位回收与 `MpShardHandle`。
- [mpath-boot](./mpath-boot)：可复用的双栈 4 通道打洞、UDP 竞速、TCP 同时打开、热汇聚与漫游引导层，供 `msync` 与 `bbb` 等上层工具直接接入。
- [mpath-ssh](./mpath-ssh)：基于 `hio` 原生实现的异步 SSHv2 控制面通道，无需派生外部 `ssh` 进程即可经标准流传输 `ControlMsg`。

### 应用终端、同步引擎与仿真包

- [bbb-term](./bbb-term)：无运行时依赖的终端状态机（VT 解析器、Screen 网格差异计算、ANSI 增量渲染与本地推测回显引擎）。
- [bbb](./bbb)：跨平台多路径弱网交互终端与单行命令执行工具，结合 `mpath-boot` 全通道打洞、`bbb-term` 预测回显与无缝自动重连。
- [msync](./msync)：基于 FastCDC 分块、范围摘要比对、零 RTT 增量直推、`Rc<[ChunkMeta]>` 与每核 SPSC `ComputePool`、自适应 `zstd` 透传、SSH 控制引导、操作系统随机固定多端口池与解耦 UDP/TCP 并发的多路径高速增量同步引擎。
- [mpath-sim](./mpath-sim)：确定性离散事件网络仿真、ISP 令牌桶限速、`ChannelData` 复用中继 `RelayLink`、9 态虚拟 NAT 与端到端故障注入及 NAT 打洞测试包（`publish = false`）。
