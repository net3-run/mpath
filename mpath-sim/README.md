[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# 确定性网络与 NAT 模拟器

`mpath-sim` 让多路径协议在纯内存中运行：虚拟时钟推进离散事件，9 状态 NAT 网关决定映射与过滤，链路按配置施加时延、丢包、限速，同一份代码可在毫秒内跑完分钟级的 WAN 场景且结果可复现。

它不绑定真实网卡，也不依赖异步运行时，通过 `SimWorld` 暴露节点、socket、链路与打洞宿主，供单元测试与回归用例直接驱动。

- [使用与接口](#使用与接口)
  - [`SimWorld`](#simworld)
  - [`LinkProfile`](#linkprofile)
  - [`SimNat`](#simnat)
  - [驱动会话](#驱动会话)
  - [打洞与中继](#打洞与中继)
  - [抓包与轨迹](#抓包与轨迹)
  - [相关 crate](#相关-crate)

## 使用与接口

```rust
//! 演示在确定性虚拟网络中完成握手并传输一条流。

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // 固定种子让丢包、抖动与时序完全可复现
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // 绑定虚拟 socket，并取得服务端的公网地址
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // 每次推进 2 ms 虚拟时间，直到双方握手完成
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // 发送一条流并在对端读取，最后带 FIN 结束
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("虚拟时间 {:?} 收到 {} 字节", world.elapsed(), got.len());
  Ok(())
}
```

完整代码见 [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs)。

### `SimWorld`

`SimWorld::new(seed)` 创建可克隆的世界句柄，相同种子与操作序列产生相同结果。

- `add_node` / `add_node_with_nat`：加入节点及 NAT 行为，返回节点 ID。
- `bind_socket` / `bind_socket_with_mtu`：在节点上绑定虚拟 UDP 或 TCP socket。
- `node_pub_addr`：取节点经 NAT 映射后的公网地址。
- `set_node_profile` / `set_socket_profile`：替换链路参数。
- `set_blackout` / `set_socket_blackout`：模拟链路中断。
- `rebind_nat`：让节点更换公网 IP，覆盖漫游场景。
- `node_stat`：读取累计收发、丢包与 ECN 计数。
- `now` / `elapsed` / `advance_by` / `step`：推进虚拟时间。
- `enable_pcap` / `take_pcap`、`enable_trace` / `take_trace`：抓包与逐包头部轨迹。

### `LinkProfile`

描述一条单向链路的物理与运营商特征，默认值即一条 20 ms 干净链路：

- `prop_delay`、`jitter`：传播时延与均匀抖动。
- `bw_bps`、`queue_byte_cap`：DropTail 瓶颈带宽与队列上限。
- `policer_bps`、`policer_burst_byte`、`policer_peak_bps`、`policer_peak_burst_byte`、`policer_ecn`：单速率或双速率令牌桶，可丢包或打 ECN。
- `loss_ppm`、`ge_enter_ppm`、`ge_stay_ppm`：独立丢包与 Gilbert-Elliott 突发丢包。
- `reorder_ppm`、`reorder_delay`、`heavy_tail_ppm`、`heavy_tail_delay`：乱序与重尾时延尖峰。
- `ack_compress_span`：合并小 ACK。
- `blackout`、`block_udp`、`mtu`：断链、仅阻断 UDP、路径 MTU 黑洞。
- `codel_target`、`codel_interval`、`codel_ecn`：CoDel 主动队列管理。
- `tcp_rto`：可靠 TCP 载体丢段后的重传等待。

`SimLinkStat` 汇总每方向收发字节/包数，以及随机、队列、令牌桶、NAT、MTU、CoDel、黑洞等丢包原因与 ECN 标记、TCP 重传计数。

### `SimNat`

`SimNat` 是按 `NatType` 路由的真实状态网关：为锥形 NAT 维护端点无关映射，为对称 NAT 按目的元组分配端口，并分别实现端点无关、地址相关、端口相关的入站过滤。`with_port_range` 可收窄或放宽映射端口空间，用于制造硬对称场景。

### 驱动会话

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`：推进一对会话的收发与定时器。
- `drive_flow_li(world, flow_li, step)`：同时推进多组 `SimFlow`，共享同一瓶颈节点。
- `run_pair(world, future_a, future_b, max_sim_dur)`：在虚拟时间上并发轮询两个 future，适合打洞等异步流程。

### 打洞与中继

`world.host(node_id)` 返回 `SimPunchHost`，实现 `mpath_punch::PunchHost`，让真实打洞策略在模拟节点上运行。`SimControlPair::new(world, ep_a, ep_b, one_way)` 生成一对带传播时延的控制通道，同时实现 `ControlChannel` 与 `PunchSignal`。

`RelayLink::new(inner, relay_addr, peer_addr, channel)` 在任意链路上加 4 字节 `ChannelData` 头，按通道复用中继流量；`RelayQueue::push_drop_oldest` 与 `PushOutcome` 提供有界队列与丢弃策略，`ChannelDataHdr` 负责头部编解码。

### 抓包与轨迹

`PcapWriter` 可写出 libpcap 格式，便于用 Wireshark 检查；`SimPacketTrace` 记录每个已发送报文的节点、包类型、序号与长度，用于断言开销与 FEC 比例。

### 相关 crate

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：被测的 sans-I/O 会话。
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：链路与缓冲抽象。
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT 类型定义。
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：在模拟宿主上运行打洞策略。
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：同一会话在真实运行时上的实现。

