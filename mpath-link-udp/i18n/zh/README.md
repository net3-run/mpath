# 多端口并行数据报池

为 [mpath-link](https://radicle.network/nodes/oak.radicle.garden/rad:zgk44J9zU8pRPnDKp728odrhXCbC/tree/crate/foundation/mpath-link) 提供多端口并行 UDP 后端，单池绑定 1 至 64 个本地端口以绕过五元组哈希锁定与单队列锁竞争。

发送按端口轮询分发，接收统一排空多端口缓冲；Linux 上以 `sendmmsg`/`recvmmsg` 批量收发，并启用 `UDP_SEGMENT` 分段发送，不支持时自动降级回退。

## 使用与接口

```rust
//! Demonstrates binding a 4-port `UdpLink` pool and querying kernel metadata.

use mpath_link::{DatagramLink, LinkId, LinkKind};
use mpath_link_udp::{UdpConfig, UdpLink};

fn main() -> mpath_link_udp::Result<()> {
  let cfg = UdpConfig {
    port_cnt: 4,
    ..UdpConfig::default()
  };
  let mut link = UdpLink::bind(&cfg, LinkId(1), LinkKind::UdpV4)?;
  assert_eq!(link.pool().port_cnt(), 4);

  let mut rx_buf = [0u8; 2048];
  let _ = link.try_recv(&mut rx_buf);
  link.close();
  Ok(())
}
```

### `UdpConfig`

配置本地端口列表或连续端口数、读写缓冲区上限（4 至 8 MiB）、初始 MTU 提示、GSO 与 ECN 开关。

### `UdpLink` 与 `MultiUdpPool`

- `UdpLink::bind`：按指定地址族绑定端口池并探测 GSO 能力。
- `pool`：访问内部端口数量、描述符列表与实际生效的内核缓冲区大小。
