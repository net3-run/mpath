# 多路径并发可靠传输协议

提供独立可引入的多源多路径可靠传输协议 `mpath-core`，基于纯状态机核心，可在同一会话内为不同数据流同时分配控制、高速或低优先级不卡拥塞通道。

支持每路径独立包号空间、64 位跨路径选择性负确认 `SNACK`、三阶段 `ACK_FREQUENCY` 降频确认、零运算尾包跨路径克隆、多端口对角调度与 `Probe` 指数退避探测重启。

零异步运行时依赖：`FlightRing` 定长环以 O(1) 维护在途包，滑动位图 `RecvBitmap` 记录乱序到达，事务式包回滚在解析失败时不留残状态，接收侧经 `on_datagram_bytes` 从 `Bytes` 直接切片负载。

## 使用与接口

```rust
//! Demonstrates establishing a `MpConn` over `UdpLink` and exchanging data
//! across distinct congestion lanes.

use std::time::{Duration, Instant};

use bytes::Bytes;
use mpath_core::{MpConfig, MpConn, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{DatagramLink, LinkId, LinkKind};
use mpath_link_udp::{UdpConfig, UdpLink};

fn main() -> aok::Result<()> {
  let srv_link = UdpLink::bind(
    &UdpConfig {
      port_cnt: 2,
      ..UdpConfig::default()
    },
    LinkId(1),
    LinkKind::UdpV4,
  )?;
  let srv_addr = srv_link.meta().local;
  let cli_link = UdpLink::bind(
    &UdpConfig {
      port_cnt: 2,
      ..UdpConfig::default()
    },
    LinkId(2),
    LinkKind::UdpV4,
  )?;

  let now = Instant::now();
  let mut server = MpConn::listen(vec![srv_link], MpConfig::default(), now)?;
  let mut client = MpConn::connect(vec![cli_link], vec![srv_addr], MpConfig::default(), now)?;

  for _ in 0..20 {
    let _ = client.drive_once(Duration::from_millis(5));
    let _ = server.drive_once(Duration::from_millis(5));
    if server.accepted() && client.state() == SessionState::Active {
      break;
    }
  }

  let stream_id = client.open_stream(StreamClass::Highspeed, true)?;
  let _ = client.send_all(stream_id, Bytes::from_static(b"hello mp"));
  client.close(CloseReason::Normal);
  Ok(())
}
```

### `MpSession`

纯状态机协议核心：负责连接握手、独立路径包号空间、跨路径 `SNACK` 负确认重注入与双路延迟隔离、三阶段自适应确认频率、高损路径尾包克隆、双拥塞通道配额及 RFC 8899 无序号 MTU 探测。

### `MpConn`

基于 [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link) 与 POSIX `poll` 的单线程驱动封装，支持在途原地热切单流优先级或全局拥塞家族。

### `CompioMpConn`

完成式异步零拷贝驱动实现已拆分至 [mpath-compio](https://atomgit.com/net3/mpath/tree/main/mpath-compio)，通过 [compio](https://crates.io/crates/compio) 异步完成环路、[crossfire](https://crates.io/crates/crossfire) 有界通道、定长 `SlabPage` 对象池与 Linux `UDP_SEGMENT` GSO 批量发包对接绑核工作线程。
