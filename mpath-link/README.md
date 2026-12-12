[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# 无运行时数据报链路

为传输层定义与套接字实现解耦的链路模型：`LinkAddr` / `LinkMeta` 描述地址、MTU 与能力，`AsyncLink` / `OwnedBuf` 描述归还所有权式的异步收发。

多路径引擎按 `LinkAddr` 选择链路，按 `LinkCaps` 决定批处理、GSO、ECN 与 MTU 探测，不需要了解底层是 UDP、TCP、中继还是内存回环。

线格式由 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 实现；异步驱动可对接 [hio](https://atomgit.com/net3/hio)。

- [使用与接口](#使用与接口)
  - [`LinkAddr` 与 `LinkMeta`](#linkaddr-与-linkmeta)
  - [可选 IP 编解码](#可选-ip-编解码)
  - [`LinkKind` 与 `LinkCaps`](#linkkind-与-linkcaps)
  - [`RxMeta`](#rxmeta)
  - [`AsyncLink` 与 `OwnedBuf`](#asynclink-与-ownedbuf)

## 使用与接口

```rust
//! 演示构造并往返编解码 `LinkAddr` 与 `LinkMeta`。

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // 编码后从同一缓冲区解码，地址应完全还原
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // 绑定链路时一次填写静态元信息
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

### `LinkAddr` 与 `LinkMeta`

`LinkAddr` 用统一布局表示各种链路地址：`kind`、`port_hint`、16 字节 `ip`（IPv4 存为 `::ffff:a.b.c.d`）与 `scope_id`，定长编码为 `ADDR_WIRE_LEN` 字节。

`unspec(kind)` 生成占位地址；`loopback_v4(port)` 构造 `127.0.0.1` 的 IPv4 回环链路地址，供测试与回环基准使用；`from_socket_addr` / `from_tcp_addr` 从 `SocketAddr` 构造；`to_socket_addr` 只对 UDP/TCP 地址返回结果；`is_v4_mapped` 判断 IPv4 映射前缀。

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` 判断地址是否全球可路由，排除私有网段、CGNAT、Fake-IP、回环、链路本地与文档地址；`mpath-pubip` 与 `mpath-doh` 复用这套判断。

`LinkMeta` 是绑定后不再变化的描述：链路编号 `id`、类型 `kind`、能力 `caps`、单包上限 `mtu`、GSO 最大分段数 `gso_max_seg` 与本地地址 `local`。

### 可选 IP 编解码

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 用 1 字节族标记（`0` / `4` / `6`）+ 4/16 字节地址编码可选 IPv4/IPv6 端点，供 `bbb` 与 `msync` 的控制面报文复用。

### `LinkKind` 与 `LinkCaps`

`LinkKind` 覆盖 `UdpV4` / `UdpV6` / `UdpDual`、`TcpV4` / `TcpV6` / `TcpDual`、`Relay`、`Overlay`、`InMemory` 与 `Custom`；`is_udp` / `is_tcp` / `is_socket` 用于分支。

`LinkCaps` 是 `u16` 能力位：

- `BATCH_SEND` / `BATCH_RECV`：批量收发。
- `GSO` / `GRO`：发送分段卸载与接收聚合。
- `ECN`：可读写 ECN 标记。
- `IPV6`：IPv6 链路。
- `LOCAL_ONLY`：仅本机可用。
- `RELIABLE_STREAM`：可靠有序流载体，跳过包级重传与拥塞控制。
- `MULTIPLEX_RELAY`：中继复用帧格式。
- `MAY_FRAGMENT`：无法保证不分片，跳过向上 MTU 探测。

### `RxMeta`

接收完成元信息：`len` 有效字节数、`src` 对端地址、`gso_seg` 聚合分段数、`ecn` ECN 位、`head` 明文起始偏移与 `buf_idx` 槽位索引。`plain` 构造无卸载信息的默认值。

### `AsyncLink` 与 `OwnedBuf`

`OwnedBuf` 是池化缓冲的所有权抽象：`as_slice` / `as_mut_slice`、`clear`、`copy_from`、`try_copy_from`（容量不足返回 `false`）、`truncate`、`capacity`，以及可选的 `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`。`Vec<u8>` 已实现该特征。

`AsyncLink<B: OwnedBuf>` 不绑定运行时，返回的 future 不带 `Send` 约束：

- `meta`：返回 `&LinkMeta`。
- `send_to(dst, buf)` / `recv_from(buf)`：收发后归还缓冲，返回 `(结果, buf)`。
- `recv_meta_from(buf)`：附带 `RxMeta`；`recv_meta_bytes` 直接收进 `BytesMut`，不支持的后端返回 `Unsupported`。
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`：非阻塞快路径，`None` 表示 `WouldBlock` 或不支持。
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`：预留头部、原地封装与发送已备好的缓冲。

