# 无运行时数据报链路特征

定义同步非阻塞、可轮询的数据报链路抽象，隔离传输协议层与底层套接字或隧道后端，仅依赖 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 与 `thiserror`。

多路径引擎通过特征调用收发与描述符注册，不绑定具体异步运行时。

## 使用与接口

```rust
//! Demonstrates constructing and round-tripping `LinkAddr`, `LinkMeta` and
//! inspecting the `DatagramLink` trait boundary.

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  let meta = LinkMeta {
    id: LinkId(1),
    kind: LinkKind::UdpV4,
    caps: LinkCaps::BATCH_SEND | LinkCaps::BATCH_RECV,
    mtu: 1472,
    gso_max_seg: 1,
    local: addr,
  };
  assert!(meta.kind.is_udp());
  Ok(())
}
```

### `DatagramLink`

同步非阻塞链路特征，所有方法不阻塞当前线程：

- `meta`：返回链路标识、族类、MTU 与能力掩码。
- `poll_fd`：返回供 `poll` / `epoll` / `kqueue` 监听的底层文件描述符。
- `try_send` / `try_send_batch` / `try_send_gso`：队列满时返回 `WouldBlock` 语义。
- `try_recv` / `try_recv_batch`：空队列返回 `Ok(None)`，支持返回对端地址与 ECN/时间戳元信息。
- `set_tos_ecn` / `close`：设置 ECN 标记或关闭底层资源。

### `LinkFactory`

根据地址族、配置或运行时条件构造具体链路实例的工厂特征。
