[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# 运行时无关的 NAT 打洞协调

`mpath-punch` 负责在 NAT 之后把两条路径打通：交换双方 NAT 类型与候选地址，选择直连、锥形、对称或中继策略，并在探测成功后交出可直接交给会话的链路；UDP 不可用时还可改用 TCP 同时打开。

crate 本身不碰 socket 与时钟，全部 I/O 通过 `PunchHost`，全部信令通过 `PunchSignal` 注入，因此同一套策略可运行在真实 `hio` 运行时的 [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) 上，也可运行在确定性模拟器 [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) 中。

- [使用与接口](#使用与接口)
  - [策略选择](#策略选择)
  - [`PunchProfile` 与候选地址](#punchprofile-与候选地址)
  - [`PunchPacket`](#punchpacket)
  - [`PunchCoordinator`](#punchcoordinator)
  - [内置策略](#内置策略)
  - [`PunchHost` 与 `PunchSignal`](#punchhost-与-punchsignal)
  - [相关 crate](#相关-crate)

## 使用与接口

```rust
//! 演示按双方 NAT 类型选择打洞策略，并校验打洞探测报文。

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // 锥形 NAT 对可预测对称 NAT 使用对称侧端口预测
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // 探测包固定 32 字节，带 magic 与 CRC32 校验
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // 对端以自身 nonce 回复 Pong
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

完整代码见 [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs)。

### 策略选择

`select_punch_method(local, remote)` 把双方 `NatType` 折叠为 `UdpNatClass`（`Open`、`Cone`、`EasySym`、`HardSym`、`Unknown`），再查决策表得到 `PunchMethod`：

- `Direct`：双方都在公网，直接连。
- `Cone`：任一侧为开放或双方均为锥形。
- `SymToCone`：锥形与对称组合。
- `BothEasySym`：双方都是可预测步长的对称 NAT。
- `TcpSimOpen`：由调用方在 UDP 路径不可用时另行选用 `TcpPuncher`，决策表不会返回它。
- `RelayOnly`：任一侧未知或硬对称，只能走中继。

### `PunchProfile` 与候选地址

`PunchProfile` 携带 `nat`、预测步长 `stride`、用于冲突裁决的 `nonce`，以及最多 `MAX_CANDIDATE_CNT` 个 `Candidate`。`Candidate` 由 `LinkAddr`、优先级与是否为反射地址组成。实现 `Encode` / `Decode`，可直接放进控制消息载荷。

### `PunchPacket`

固定 32 字节探测包，magic 与版本后依次是 `kind`（`Ping` / `Pong`）、`flag`、`session_token`、`sender_nonce`、`seq`，末尾 4 字节为 CRC32。

- `ping(session_token, sender_nonce, seq)` 生成探测。
- `pong(local_nonce)` 生成应答。
- `encode_to(buf)` 写入并返回长度。
- `decode_verify(pkt)` 校验长度、magic、版本与 CRC32。

### `PunchCoordinator`

协调一次打洞的完整流程：

- `negotiate(signal, local, req_id)` 交换 `PunchProfile`，按 `nonce` 大小得到 `GlareRole`，并返回远端 profile、选中的方法与角色。
- `run_strategy(peer_key, role, ctx, strategy)` 在退避、黑名单与对称打洞互斥锁的保护下执行策略，返回 `Vec<PunchedPath>`。

`resolve_glare` 是确定性的同时发起裁决。`PunchBackoff` 按失败次数指数退避，`PunchBlacklist` 在连续失败后暂时封禁对端，`SymPunchLock` 保证同一时刻只跑一个重型对称打洞。

### 内置策略

- `ConePuncher`：交换候选地址后双向发探测，适用于锥形 NAT。
- `SymPuncher`：`sym_to_cone()` 用于锥形对对称，`both_easy_sym()` 用于双方可预测对称；内部用 `PortSpray` 在预测端口附近喷洒。
- `TcpPuncher`：复用同一本地端口做 TCP 同时打开并验证连接。

它们都实现 `PunchStrategy`，提供 `method`、`signal_range`、`initiate` 与 `respond`，由 `PunchCoordinator` 调用。

### `PunchHost` 与 `PunchSignal`

`PunchHost` 抽象 I/O 与时钟：分配/回收缓冲、绑定 UDP、绑定端口池、TCP 同时打开、睡眠、当前时间、反射地址与 TTL 设置。真实实现见 `mpath-hio` 的 `HioPunchHost` 与 `ObfsPunchHost`，模拟实现见 `SimPunchHost`。

`PunchSignal` 只要求发送与接收 `ControlMsg`。`CtlPunchSignal` 可把任意 `mpath_ctl::ControlChannel` 适配成信令通道。

### 相关 crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT 类型与步长。
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl)：控制消息与信令通道。
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：链路与地址抽象。
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：真实 socket 宿主。
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：确定性宿主与 NAT 模拟。

