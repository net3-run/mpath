# 无运行时数据报链路特征

定义无运行时耦合的链路地址与异步零拷贝抽象，隔离传输协议层与底层套接字或隧道后端，仅依赖 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 与 `thiserror`。

多路径引擎通过特征调用收发与元信息查询，不绑定具体异步运行时。

## 使用与接口

```rust
//! 演示构造并编解码往返 `LinkAddr` 与 `LinkMeta`。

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

### `AsyncLink<B: OwnedBuf>` 与 `OwnedBuf`

基于所有权归还的异步零拷贝链路特征，不依赖特定异步运行时：

- `OwnedBuf`：所有权归还式缓冲特征（如 `SlabPage` 或 `Vec<u8>`），提供连续可读切片与可变可写区间；`try_copy_from` 在目标容量不足时返回 `false`，避免静默截断。
- `meta`：返回链路标识、地址族类、MTU、GSO 最大分段数与本地地址 `LinkMeta`。
- `send_to(dst, buf)`：发送数据报至目标 `LinkAddr`，完成后原路归还缓冲 `B` 的所有权与实发字节数。
- `recv_from(buf)`：接收数据报写入缓冲 `B`，返回 `((实收字节数, 对端地址), B)`。
- `recv_meta_from(buf)`：在 `recv_from` 基础上归还完整接收元信息，供 GRO 分段与 ECN 路径使用。
- `recv_meta_bytes(buf)`：直接把数据报收进 `BytesMut` 并归还所有权；默认实现返回 `Unsupported`，支持的后端可让首个完成事件避开页分配与复制。
- `send_many` / `recv_many` / `close`：支持批量发包与底层连接关闭。
