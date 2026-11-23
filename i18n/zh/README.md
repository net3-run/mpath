# 多路径多载体传输架构

`mpath` 是面向高延迟、高丢包与弱算力跨平台节点的独立多路径传输协议栈，采用 `compio` 完成式异步驱动与零拷贝缓冲池，将控制面建联、NAT 穿透打洞、多载体收发与按流拥塞控制解耦为可插拔 crate 族。

## 模块边界与依赖拓扑

```mermaid
flowchart TD
  App["上层应用或虚拟网络"] --> Compio["mpath-compio (compio 零拷贝运行时与装配层)"]
  Msync["msync (多路径增量同步引擎与命令行)"] --> Compio
  Msync --> Ctl["mpath-ctl (ControlBootstrap / ControlChannel / ControlMsg)"]
  Msync --> Punch["mpath-punch (PunchStrategy / PunchCoordinator / PunchHost)"]
  Msync --> Ssh["mpath-ssh (原生 compio SSHv2 控制通道)"]
  Msync --> Tcp["mpath-link-tcp (泛型成帧 TCP 载体)"]
  Compio --> Core["mpath-core (sans-I/O 多路径状态机)"]
  Compio --> Ctl
  Compio --> Punch
  Compio --> Tcp
  Compio --> Relay["mpath-link-relay (泛型复用中继载体)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat["mpath-nat (NatType / STUN / UPnP / NAT-PMP)"]
  Punch --> Link["mpath-link (DatagramLink / AsyncLink / OwnedBuf)"]
  PunchCone["mpath-punch-cone (0x0200)"] --> Punch
  PunchSym["mpath-punch-sym (0x0300)"] --> Punch
  PunchTcp["mpath-punch-tcp (0x0400)"] --> Punch

  Nat --> Link
  Core --> Link
  Core --> Mix["mpath-cc-mix (多策略静态枚举分发)"]
  Mix --> High["mpath-cc-highspeed"]
  Mix --> Smooth["mpath-cc-smooth"]
  Mix --> Balanced["mpath-cc-balanced"]
  Mix --> Fixed["mpath-cc-fixed"]
  High --> Cc["mpath-cc (CcAlgorithm / CoreState)"]
  Smooth --> Cc
  Balanced --> Cc
  Fixed --> Cc

  Udp["mpath-link-udp"] --> Link
  Tcp --> Link
  Relay --> Link

  SimNet["mpath-sim-net (publish=false)"] --> Core
  SimNet --> Punch
  SimNet --> Relay
  SimCase["mpath-sim-case (publish=false)"] --> SimNet
  SimCase --> PunchCone
  SimCase --> PunchSym
  SimCase --> PunchTcp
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
  participant A as 节点 A (mpath-compio / 仿真)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as 节点 B

  A->>Ctl: 建联控制通道 (SSH stdio / Yggdrasil / Mycelium / Veilid / 中继)
  Ctl-->>B: 建立双向可靠控制通道
  Note over A,B: 保底路径就绪，可通过 mpath-link-relay 零等待建会话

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
    Note over A,B: 进入退避与黑名单保护，保留 mpath-link-relay 兜底通路
  end
```

## 异步与零拷贝设计

- 完成式所有权传递：`AsyncLink<B: OwnedBuf>` 通过 `send_to(dst, buf)` 与 `recv_from(buf)` 原路归还缓冲所有权，配合 `SlabPage` 与 `LocalSlabPool` 实现稳态零堆分配，在 Linux 自动启用 `UDP_SEGMENT` 批发，在 Windows 与 macOS 无缝运行。
- 控制面与数据面解耦：`ControlBootstrap` 与 `ControlChannel` 仅负责初始信令建联与无耦合消息分发，适配 Yggdrasil、Mycelium、Veilid、中继或直连引导。
- 对称可插拔打洞：`PunchStrategy<B, H>` 统一封装主动端 `initiate` 与被动端 `respond`，同一套 `mpath-punch-cone`、`mpath-punch-sym` 与 `mpath-punch-tcp` 代码可直接在真实 `CompioPunchHost` 与离散仿真 `SimPunchHost` 上执行，打洞成功后零 `fd` 切换直接移交 `mpath-core`。
- 按流双通道拥塞调度：`StreamClass` 为高吞吐与点播流分配 `Highspeed`，为后台同步流分配 `Smooth`，同一连接内独立记账并支持无损热切换；声明 `RELIABLE_STREAM` 的 TCP 子路径跳过包级重传与二次拥塞控制，避免拥塞雪崩。

## 网络仿真选型与内置框架

Rust 常见网络仿真方案对比如下：

| 方案                             | 运行机制                                          | 适用层级                         | 与 `compio` 及传输状态机契合度                                               |
| :------------------------------- | :------------------------------------------------ | :------------------------------- | :--------------------------------------------------------------------------- |
| `bach`                           | 确定性虚拟时钟与可组合队列                        | UDP / QUIC 协议栈                | 思路最接近，但不原生适配 `AsyncLink<OwnedBuf>` 与多路径 NAT 矩阵             |
| `turmoil`                        | 拦截 `tokio::net` 注入延迟与丢包                  | Tokio 分布式服务                 | 绑定 `tokio`，不适用于 sans-I/O 与 `compio`                                  |
| `madsim`                         | 替换 Tokio 运行时并劫持时钟与随机源               | Tokio 集群确定性测试             | 强绑定 `tokio`，引入重度运行时耦合                                           |
| `Linkem`                         | Linux `netns` 与内核 `netem` 虚拟网卡             | Linux 真实二进制黑盒压测         | 依赖 Linux root 权限，无法在 macOS 本地毫秒级复现                            |
| [mpath-sim-net](./mpath-sim-net) | 确定性离散事件时钟、`LinkProfile` 与 9 态虚拟 NAT | 协议内核、打洞机与 `compio` 驱动 | 零外部运行时依赖，支持 10s 内毫秒级复现广域网丢包、ISP 令牌桶限速与 NAT 打洞 |

仿真 crate 在 `Cargo.toml` 中设置 `publish = false`，问题优先在 [mpath-sim-case](./mpath-sim-case) 中离线复现与修复，再做多机公网实测。

## Crate 清单

### 1. 基础抽象与接口层

- [mpath-codec](./mpath-codec)：无外部重型依赖的二进制编解码器，定义 `Reader`、`Writer`、`Encode` 与 `Decode`。
- [mpath-link](./mpath-link)：无运行时耦合的链路地址与能力位模型，定义同步 `DatagramLink` 与零拷贝异步 `AsyncLink<B: OwnedBuf>`。
- [mpath-ctl](./mpath-ctl)：解耦的控制面建联与信令通道抽象，定义 `ControlBootstrap`、`ControlChannel`、`PeerEndpoint` 与分域 `ControlMsg`。
- [mpath-nat](./mpath-nat)：9 态 `NatType` 模型、RFC 5389 STUN 编解码、`NatClassifier` 与 UPnP IGD / NAT-PMP 租约状态机。

### 2. 可插拔拥塞控制策略层

- [mpath-cc](./mpath-cc)：纯拥塞控制接口层，定义 `CcAlgorithm` trait 与共享 `CoreState`（RTT、PTO、pacing 与丢包窗口统计）。
- [mpath-cc-highspeed](./mpath-cc-highspeed)：高速策略实现，面向高带宽、高随机丢包链路的大块与点播流。
- [mpath-cc-smooth](./mpath-cc-smooth)：温和退让策略实现，依据排队延迟梯度退让，用于后台低干扰传输。
- [mpath-cc-balanced](./mpath-cc-balanced)：均衡模式策略实现，提供 TCP 友好的 CUBIC 行为。
- [mpath-cc-fixed](./mpath-cc-fixed)：恒定速率策略实现，按配置固定 pacing 与窗口运行。
- [mpath-cc-mix](./mpath-cc-mix)：静态枚举策略聚合器，通过 `Congestion` 实现零虚表开销的无损热切换。

### 3. 协议内核、打洞协调与运行时层

- [mpath-core](./mpath-core)：纯 sans-I/O 多路径 ARQ 状态机，提供独立包号空间、`FlightRing` 定长环形在途追踪、滑动位图 `RecvBitmap`、跨路径 64-bit `SNACK`、`ACK_FREQUENCY` 降频、`SkipSeq` 退休、`RELIABLE_STREAM` 旁路、微冗余尾包克隆与 `on_datagram_bytes` 零拷贝接收路径。
- [mpath-punch](./mpath-punch)：运行时无关的打洞协调层，定义 `PunchSignal`、`PunchHost<B>`、对称 `PunchStrategy<B, H>` 与带防撞裁决、退避、黑名单及并发锁的 `PunchCoordinator`。
- [mpath-compio](./mpath-compio)：基于 `compio` 的完成式零拷贝运行时，提供 `SlabPage`、定期缩容的 `LocalSlabPool`、`sendmmsg`/`recvmmsg` 批处理收发、`rx_arena` 零拷贝切片、`CompioUdpLink`、`CompioPunchHost`、泛型多路径驱动与共享线速遥测的线程外句柄 `MpShardHandle`。

### 4. 具体载体与打洞策略层

- [mpath-link-udp](./mpath-link-udp)：非阻塞多端口 UDP 载体池，支持 Linux 批量收发与 `UDP_SEGMENT` 卸载。
- [mpath-link-tcp](./mpath-link-tcp)：基于 `compio` 且泛化缓冲类型 `B` 的多流成帧 TCP 载体，声明 `RELIABLE_STREAM` 避免包级重传死锁。
- [mpath-link-relay](./mpath-link-relay)：基于泛型 `AsyncLink<B>` 的 4 字节 `ChannelData` 复用中继载体，提供有界保新弃旧队列并同时兼容真实运行时与仿真网络。
- [mpath-ssh](./mpath-ssh)：基于 `compio` 原生实现的异步 SSHv2 控制面通道，无需派生外部 `ssh` 进程即可经标准流传输 `ControlMsg`。
- [mpath-punch-cone](./mpath-punch-cone)：基于 `PunchStrategy` 的多端口 Cone-to-Cone UDP 并发打洞策略。
- [mpath-punch-sym](./mpath-punch-sym)：基于 `PunchStrategy` 的对称 NAT 端口预测及并发套接字数组打洞策略。
- [mpath-punch-tcp](./mpath-punch-tcp)：基于 `PunchStrategy` 的 TCP 同时打开打洞策略。

### 5. 上层同步应用

- [msync](./msync)：基于 FastCDC 分块、范围摘要比对、零 RTT 增量直推、`Bytes` 全链路零拷贝、基于真实线速的自适应 `zstd` 透传、SSH 控制引导与多路径打洞的高速增量同步库与命令行工具。

### 6. 确定性网络仿真层（`publish = false`）

- [mpath-sim-net](./mpath-sim-net)：确定性离散事件网络仿真器，支持延迟抖动、DropTail 瓶颈、无队列 ISP 令牌桶限速、突发丢包、乱序、9 态虚拟 NAT 路由与 PCAP 导出。
- [mpath-sim-case](./mpath-sim-case)：覆盖 400ms 高丢包广域网、70 Mbps 无队列 policer、前后台流共存、传输中路径故障切换、NAT 重绑迁移、跨洋限速叠加高丢包的实测校准、NAT 全组合打洞与 UDP 阻断切 TCP 的回归仿真场景库。
