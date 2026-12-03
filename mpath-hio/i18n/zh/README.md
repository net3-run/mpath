# 基于 hio 的多路径传输适配层

`mpath-hio` 把 sans-I/O 的 [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) 会话接到 [hio](https://atomgit.com/net3/hio) 运行时。

一个 reactor 任务持有会话状态，若干收发任务驱动底层链路，跨线程调用方通过有界的分片句柄与 reactor 通信。本 crate 只做适配：零拷贝页池、UDP/TCP 载体、共享端口多路复用与打洞宿主，不重复实现 hio 的运行时与调度。

## 性能对比

${ ./bench/overview.md }

## 使用与接口

```rust
//! 演示在 hio 运行时上建立双链路 UDP 多路径会话并传输一条流。

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // 服务端在端口 0 上绑定两条 UDP 链路，accept 后才真正占端口
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // 客户端绑定同址两条链路，并以服务端实际地址建立对称的两条路径
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // 打开一条有序高速流，发送后立即带 FIN 关闭写方向
    let stream = client
      .handle()
      .open_stream(StreamClass::Highspeed, true)
      .await?;
    client
      .handle()
      .send(stream, Bytes::from_static(b"hello mpath-hio"), true)
      .await?;

    let chunk = server
      .handle()
      .recv()
      .await
      .ok_or_else(|| io::Error::other("no chunk"))?;
    println!("收到 {} 字节", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

完整代码见 [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs)。

### `SlabPage` 与 `LocalSlabPool`

`SlabPage` 是来自线程本地 arena 的可复用页，`SLAB_CAP` 为 2 KiB。它实现 `mpath_link::OwnedBuf`，并用头部游标记录预留空间：

- `clear` / `copy_from` / `try_copy_from`：复用同一块内存重写内容。
- `reserve_head` / `advance` / `unadvance`：在链路上原地加头、去头，不搬移负载。
- `prepare_for_rx` / `prepare_len`：接收前整理长度与可写区间。

`LocalSlabPool::new(prealloc)` 预分配 arena，`take` 取默认页，`take_for(cap)` 取能容纳 `cap` 的最小页，`SlabPage` 随 `Drop` 立即归还池中，`trim_idle_rss` 在空闲时把物理页还给系统。

### UDP 与 TCP 载体

`HioUdpLink` 包装一个调优后的 UDP socket，实现 `AsyncLink<SlabPage>`：

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`：单 socket 或顺序端口池。
- `bind_reuse_port`：为多核 worker 共享同一端口，交由内核按流分发。
- 构造时探测 GSO 与 Linux `UDP_GRO`；`with_mtu` 覆盖通告的路径 MTU。
- `set_ttl` 设置 IPv4 TTL 或 IPv6 跳数，`set_ecn` 切换出站 ECN 标记。

`TcpLink` 提供 `[u16_be 长度 | 负载]` 分帧的可靠流，声明 `LinkCaps::RELIABLE_STREAM` 并通过 2 字节预留头与 `hio::buf::ByteBufMut` 支持零拷贝分帧收发（另提供 `recv_frame_bytes_mut` 直接切出可控 `BytesMut` 帧）。`connect` 建链，`connect_reuse` 与 `sim_open_reuse` 支持 TCP 同时打开，`TcpListener::bind` 与 `accept` 接受连接。`TcpError` 与 `TcpResult` 汇总错误。

### `HioMpConn` 与 `HioMpListener`

`HioMpConn` 是单会话连接句柄，底层 reactor 继续运行直到关闭：

- `connect(link_li, peer_addr_li, cfg)`：客户端拨号，路径按 `(link, peer_addr)` 成对建立。
- `listen(link_li, cfg)`：服务端在已绑定链路上建会话。
- `from_punched(role, path_li, cfg)`：直接使用打洞得到的 `PunchedPath`，保持本地与远端一一对应。
- `handle()`：取得跨核 worker 的 `&MpShardHandle`。
- `local_addr_li()`：底层链路绑定地址。
- `path_adder()` / `add_punched_path` / `add_punched_path_li`：向运行中的会话热加路径。
- `path_delivered_li()` / `path_rx_byte_li()`：逐路径累计 acked / RX 字节。
- `telemetry()`：非持有 telemetry 读取句柄。
- `into_handle()`：消费句柄，取走 `MpShardHandle` 以跨线程移动。

`HioMpListener::plan(addr, port_cnt, cfg)` 只记录绑定计划，`accept` 时在 hio 运行时内绑定端口并返回服务端 `HioMpConn<HioUdpLink>`；`plan_addr_li` 可复用指定地址。

### 共享会话句柄 `MpSessionHandle`

`HioMpConn` 与 `MuxSessionHandle` 都通过 `Deref` 复用 `MpSessionHandle`，流、数据报、握手与统计方法只实现一次：

- `open_stream` / `send` / `recv`：可靠流。
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`：不可靠数据报。
- `close`：优雅关闭。
- `wait_established` / `is_established`：等待或查询握手完成。
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：统计与路径快照。
- `handle()`：取得 `MpShardHandle`。

### `MpShardHandle`

跨核协程与 reactor 之间的有界句柄，支持 `send` / `recv` / `try_send` / `try_recv`、`open_stream`、`set_stream_class`、`switch_cc`、数据报收发与 `close`。它避免把 `Rc<RefCell<_>>` 会话状态带出 reactor 线程。

### `HioMpMux` 与 `MuxSessionHandle`

`HioMpMux` 按混淆会话 ID 复用共享 UDP 端口与一个 TCP 监听端口：

- `new(udp_li, tcp_listener_li)`：启动单线程多路复用器。
- `register(key, cfg)`：以 `ObfsKey` 注册会话，返回 `MuxSessionHandle`。
- `attach_udp_link` / `attach_tcp_link`：把漫游或回退载体挂到已有会话。
- `unregister`、`has_session`、`session_cnt`、`udp_addr_li`、`udp_port_li`、`tcp_port_li`：管理面查询。
- `send_punch`：从共享 UDP socket 发出已混淆的打洞探测包。
- `dial_mux_tcp`：向对端共享 TCP 监听端口拨号并完成认证。

`MuxSessionHandle` 是 `HioMpMux` 内注册的单会话句柄：

- `session_id()`：注册会话编号。
- `path_cnt()`：经复用器登记的当前路径数。
- 其余流、数据报、握手与统计方法通过 `Deref` 复用 `MpSessionHandle`。

`mux_driver_cfg`、`mux_runtime_builder` 与 `tcp_rx_cap` 给出服务端推荐配置。

### 打洞宿主

`HioPunchHost` 实现 [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) 的 `PunchHost`，提供 UDP 绑定、端口池、TCP 同时打开、睡眠与时钟，使打洞策略可直接运行在真实 socket 上。

`ObfsPunchHost::new(key, dir_client)` 在其上再包一层 [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)，让所有打洞策略在混淆链路上透明工作；`new_aead256` 使用方向性 AES-256-GCM 密钥。

### 相关 crate

- [hio](https://atomgit.com/net3/hio)：底层完成式异步运行时与 socket。
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：多路径协议状态机。
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：链路抽象与缓冲 trait。
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：混淆与 AEAD 包装。
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：打洞策略与协调。

## 性能评测明细

${ ./bench/detail.md }
