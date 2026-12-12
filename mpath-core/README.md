[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# 多路径可靠传输协议

`MpSession` 是无 I/O 的多路径可靠传输状态机：调用方把收到的数据报与 `Instant` 送入，取出待发数据报。握手、每路径独立包号空间、跨路径选择性重传、流调度与拥塞控制都在状态机内完成。

同一会话可按流选择 `Control` / `Highspeed` / `Smooth` 发送通道，每条路径维护高速与平滑两条拥塞控制通道；路径可追加、退役、原地接管与重绑，用于多网卡、漫游与故障切换。

核心不依赖异步运行时。线格式复用 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)，拥塞算法复用 [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc)，异步驱动见 [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) 与 [hio](https://atomgit.com/net3/hio)。

- [性能](#性能)
- [使用与接口](#使用与接口)
  - [`MpSession`](#mpsession)
  - [路径管理](#路径管理)
  - [流、拥塞与数据报](#流拥塞与数据报)
  - [观测](#观测)
  - [线格式与 FEC](#线格式与-fec)
  - [配置](#配置)
- [性能评测明细](#性能评测明细)
  - [数据面延迟](#数据面延迟)
  - [数据面吞吐](#数据面吞吐)
  - [评测方法](#评测方法)
  - [复现](#复现)

## 性能

单机 Criterion 微基准（Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`）。数据面吞吐：

![mpath-core 数据面热路径吞吐](https://x-0.kdns.fr/G-rgqcejc-5XKwTs5fJg4t6G2HHV-ksXrOOA3lrN8fU)

表内单位 `GiB/s`，越大越好：

| 负载                     |  吞吐 |
| ------------------------ | ----: |
| 数据帧头编解码           | 19.93 |
| 1 MiB 四路乱序重组       |  6.99 |
| 4 路径 5% 丢包 SACK 恢复 |  0.75 |

单次操作：帧头编解码 60.8 ns，ACK 编解码 104.0 ns；1k 包回环 1.07 ms（1.07 µs/包）。


## 使用与接口

```rust
//! 演示在内存回环队列上建立两个无运行时 `MpSession` 对端，并交换数据。

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // 取出本轮待发数据报，逐包交给对端
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // 服务端预置本地端口，客户端主动添加服务端路径
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // 往返握手，直到双方进入 Active
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // 打开高速有序流，写入并结束
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // 驱动对端重组，取出完整分块
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` 创建会话；`state`、`role`、`conv`、`is_active`、`is_closed`、`peer_caps`、`peer_mtu` 查询连接状态。

数据入口为 `on_datagram(path_id, &[u8], now)` 与零拷贝的 `on_datagram_bytes(path_id, Bytes, now)`，返回值是消耗的字节数。数据出口为 `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)`，或使用 `TxSink` 的 `poll_transmit_into` 原地写入调用方缓冲池。`next_timer(now)` 返回下一个需要驱动的时刻。

流接口：`open_stream(class, ordered)` 创建流，`queue_send` / `queue_send_or_return` 写入，`finish_stream` 结束发送，`poll_chunk` 取出 `Chunk { stream, data, fin }`，`set_stream_class` 可对活动流原地切换通道。

会话级不可靠数据报由 `max_datagram_payload`、`queue_datagram` 与 `poll_datagram` 处理。

### 路径管理

`add_path` / `add_path_with_caps` / `add_path_with_meta` 追加路径并返回路径编号。`add_path_with_meta` 按地址族选择初始 MTU 与探测上限：IPv4 从 1340 字节起、上限 1472，IPv6 从 1200 字节起、上限 1452，巨帧提示可到 8972。带 `MAY_FRAGMENT` 时跳过向上探测；支持不分片时由 `on_path_emsgsize` 零 RTT 缩窄上界，再按台地与早停步长上探。小包正常而大包连续丢失时判定黑洞，降回 1200 后按 3、8、15、30 秒退避重探。

- `add_path_at` 用新链路原地接管退役槽位，保留线路包号状态。
- `retire_path` / `retire_stale_path` 退役指定或长期无响应的路径，`free_path_slot_cnt` 查询可回收槽位。
- `rebind_path` 在地址变化后重绑对端，`find_rebind_path` 查找可重绑路径。
- `on_path_lost` 标记路径丢失，`drain_path` 在排空在途包后关闭。
- `register_peer_addr` / `is_known_peer` 维护可接受的对端地址，`observed_addr` / `announce_observed_addr` 处理 NAT 观测地址。

### 流、拥塞与数据报

`StreamClass` 分 `Control`（信令与目录）、`Highspeed`（前台批量）与 `Smooth`（后台与低延迟）；调度顺序为 `Control > Highspeed > Smooth`，`Smooth` 保留防饿死下限。`set_congestion_mode(mode, now)` 对全部非可靠路径切换 `mpath-cc` 模式。

`PathState` 为 `Probe`、`Active`、`Standby`、`Draining`、`Closed`，`is_live` 判断是否仍可承载流量。`CloseReason` 区分正常关闭、超时、忙碌、协议错误、拒绝、版本不匹配与会话不匹配等。

### 观测

`stats()` 返回 `SessionStats`，包含状态、会话号、路径数、活动路径数、窗口与在途字节、交付速率与 pacing 速率、最小 `srtt`、最大排队延迟、最差丢包率、重传包数、接收缓冲与发送队列。

`path_stat_into(&mut Vec<PathStat>)` 填充逐路径快照，字段含 `link_idx`、`slot`、`state`、`reliable`、`ipv6`、`remote`、`srtt_us`、`loss_ppm`、`cwnd`、`inflight`、`delivered`、`rx_byte`、`mtu`。`path_bind`、`path_mtu`、`path_srtt`、`path_delivered`、`path_rx_byte` 提供单项查询。

### 线格式与 FEC

`wire` 模块导出 11 字节包头、可组合帧、`AckFrame` / `SackRange`、`Hello` / `HelloAck`、`CloseReason` 与 `PacketKind` 等类型，可脱离会话构造或检查数据包。

`fec` 模块导出 `FecEncoder`、`FecDecoder` 与 `FecParityFrame`，在会话之外提供分组前向纠错；`MpConfig` 的 `fec_group_len` 与 `fec_parity_cnt` 控制会话内的默认比例。

### 配置

| 字段                               | 默认值         | 含义               |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | 初始与上限 MTU     |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | 会话窗口           |
| `path_max`                         | 32             | 路径上限           |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | 延迟与降频确认     |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | 保活与空闲超时     |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC 分组与校验包数 |
| `cc`                               | 默认           | 路径拥塞控制配置   |

## 性能评测明细

评测时间：2026-12-01；Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`。

### 数据面延迟

表内单位 `ns`，越小越好；1k 包回环按包均摊。

| 基准                     |        均值 |
| ------------------------ | ----------: |
| 数据帧头编解码           |        60.8 |
| ACK 帧编解码             |       104.0 |
| 1k 包回环收发（每包）    |     1,067.6 |
| 1 MiB 四路乱序重组       |   139,725.3 |
| 4 路径 5% 丢包 SACK 恢复 | 1,610,945.6 |

### 数据面吞吐

表内单位 `GiB/s`，越大越好。

| 基准                     |  吞吐 |
| ------------------------ | ----: |
| 数据帧头编解码           | 19.93 |
| 1 MiB 四路乱序重组       |  6.99 |
| 4 路径 5% 丢包 SACK 恢复 |  0.75 |

1k 包回环为 0.94 Mpps。

### 评测方法

每个基准独立预热 3 秒，再采集 100 个样本取均值。帧头与 ACK 编解码使用 1300 字节负载；四路径恢复固定 5% 丢包与 1.3 MB 总量；乱序重组使用 1 MiB 消息、每块乱序到达。

### 复现

```sh
cargo bench -p mpath-core --bench core_hotpath
```


