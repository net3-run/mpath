[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# 基于 hio 的多路径传输适配层

`mpath-hio` 把 sans-I/O 的 [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) 会话接到 [hio](https://atomgit.com/net3/hio) 运行时。

一个 reactor 任务持有会话状态，若干收发任务驱动底层链路，跨线程调用方通过有界的分片句柄与 reactor 通信。本 crate 只做适配：零拷贝页池、UDP/TCP 载体、共享端口多路复用与打洞宿主，不重复实现 hio 的运行时与调度。

- [性能对比](#性能对比)
- [竞品对比](#竞品对比)
  - [流吞吐](#流吞吐)
  - [往返延迟](#往返延迟)
- [内部热路径](#内部热路径)
- [使用与接口](#使用与接口)
  - [`SlabPage` 与 `LocalSlabPool`](#slabpage-与-localslabpool)
  - [UDP 与 TCP 载体](#udp-与-tcp-载体)
  - [`HioMpConn` 与 `HioMpListener`](#hiompconn-与-hiomplistener)
  - [共享会话句柄 `MpSessionHandle`](#共享会话句柄-mpsessionhandle)
  - [`MpShardHandle`](#mpshardhandle)
  - [`HioMpMux` 与 `MuxSessionHandle`](#hiompmux-与-muxsessionhandle)
  - [打洞宿主](#打洞宿主)
  - [相关 crate](#相关-crate)
- [性能评测明细](#性能评测明细)
  - [本机端到端对比](#本机端到端对比)
    - [流吞吐](#流吞吐)
    - [往返延迟](#往返延迟)
  - [内部热路径](#内部热路径)
    - [零拷贝与页池](#零拷贝与页池)
    - [定时轮](#定时轮)
    - [UDP 与 TCP](#udp-与-tcp)
    - [评测方法](#评测方法)
    - [复现](#复现)

## 性能对比

本机回环实测（3 种实现 × 2 类场景）：mpath 对 QUIC 综合约 1.5 倍（流吞吐 1.68 倍、P50 RTT 1.38 倍），对 TCP 流吞吐为 0.07 倍、P50 RTT 为 1.45 倍。

![mpath-hio 端到端流吞吐与 RTT 竞品对比](https://x-0.kdns.fr/y1QNoZmdA-MNGNat_CK9AHWiWcabbgpnSNzuT3tMEcM)

## 竞品对比

### 流吞吐

表内单位 `MiB/s`，数值越大越好：

| 实现  | 流吞吐 | 相对 mpath | 相对 QUIC |
| ----- | -----: | ---------: | --------: |
| mpath |  278.4 |       1.00 |      1.68 |
| tcp   | 3846.4 |      13.82 |     23.23 |
| quinn |  165.6 |       0.59 |      1.00 |

### 往返延迟

表内单位 `µs`，数值越小越好。相对 QUIC/TCP 格式为 `P50 比值 / P95 比值`：

| 实现  | P50 | P95 | 相对 QUIC (P50/P95) | 相对 TCP (P50/P95) |
| ----- | --: | --: | ------------------: | -----------------: |
| mpath |  29 |  41 |         0.73 / 0.76 |        1.45 / 1.41 |
| tcp   |  20 |  29 |         0.50 / 0.54 |        1.00 / 1.00 |
| quinn |  40 |  54 |         1.00 / 1.00 |        2.00 / 1.86 |

## 内部热路径

单机 Criterion 微基准（Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`）。零拷贝与页池热路径：

![mpath-hio 零拷贝与内存池热路径耗时](https://x-0.kdns.fr/wMvU8or4ymoq3KBAC71TJjXrJBoCZXE87vsyIlL9Vn0)

表内单位 `ns/op`，越小越好：

| 路径                    |   均值 |
| ----------------------- | -----: |
| GRO 共享零拷贝 44 段    |  187.2 |
| GRO 拷贝 44 段          | 1590.4 |
| 页池 seal/open 1380 B   |  183.6 |
| 堆拷贝 seal/open 1380 B |  179.3 |

UDP 64×1380 批量收发 352.0 µs（239.3 MiB/s），TCP 回环 RTT 37.2 µs；定时轮每会话 11.5 至 40.6 ns。

完整分项见文末「性能评测明细」。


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

`TcpLink` 提供 `[u16_be 长度 | 负载]` 分帧的可靠流，声明 `LinkCaps::RELIABLE_STREAM` 并通过 2 字节预留头与零拷贝 `BytesMut` 适配缓冲支持分帧收发（另提供 `recv_frame_bytes_mut` 直接切出可控 `BytesMut` 帧）。`connect` 建链，`connect_reuse` 与 `sim_open_reuse` 支持 TCP 同时打开，`TcpListener::bind` 与 `accept` 接受连接。`TcpError` 与 `TcpResult` 汇总错误。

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

### 本机端到端对比

评测环境：Apple M2 Max（12 核，64 GiB），macOS aarch64；parity `0x325c8c49406cb3d4`。

#### 流吞吐

表内单位 `MiB/s`，数值越大越好。相对倍率为当前实现除以对应基准实现：

| 实现  | stream | 相对 mpath | 相对 tcp | 相对 quinn |
| ----- | -----: | ---------: | -------: | ---------: |
| mpath |  278.4 |       1.00 |     0.07 |       1.68 |
| tcp   | 3846.4 |      13.82 |     1.00 |      23.23 |
| quinn |  165.6 |       0.59 |     0.04 |       1.00 |

#### 往返延迟

表内单位 `µs`，数值越小越好：

| 实现  | P50 | P95 | 相对 mpath P50 | 相对 mpath P95 |
| ----- | --: | --: | -------------: | -------------: |
| mpath |  29 |  41 |           1.00 |           1.00 |
| tcp   |  20 |  29 |           0.69 |           0.71 |
| quinn |  40 |  54 |           1.38 |           1.32 |

复现命令：

```sh
cargo bench -p mpath-hio --bench hio_compare -- --json
```

原始数据：[mpath-hio/bench/data/local.json](https://atomgit.com/net3/mpath/tree/main/mpath-hio/bench/data/local.json)。

### 内部热路径

评测时间：2026-12-01；Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`。

#### 零拷贝与页池

表内延迟单位 `ns`，吞吐单位 `GiB/s`。

| 路径                    |   延迟 |  吞吐 |
| ----------------------- | -----: | ----: |
| GRO 共享零拷贝 44 段    |  187.2 | 302.0 |
| GRO 拷贝 44 段          | 1590.4 |  35.6 |
| 页池 seal/open 1380 B   |  183.6 |   7.0 |
| 堆拷贝 seal/open 1380 B |  179.3 |   7.2 |

GRO 吞吐按切片或复制的字节数计算，不含后续协议处理；页池与堆路径都含一次完整 seal/open。

#### 定时轮

表内总耗时单位 `ns`，每会话耗时按会话数均摊。

| 会话数 |    总耗时 | 每会话 |
| ------ | --------: | -----: |
| 1      |      40.6 |   40.6 |
| 64     |     831.8 |   13.0 |
| 1024   |  12,930.3 |   12.6 |
| 10000  | 115,319.5 |   11.5 |

#### UDP 与 TCP

表内延迟单位 `µs`，吞吐单位 `MiB/s`。

| 基准                 |  延迟 |  吞吐 |
| -------------------- | ----: | ----: |
| UDP 64×1380 批量收发 | 352.0 | 239.3 |
| TCP 回环往返 1380 B  |  37.2 |  70.8 |

#### 评测方法

GRO 共享路径只切片 44 段超包，拷贝路径复制同样字节；页池与堆路径都完成一次 1380 字节 seal/open。UDP 基准每轮发送 64 个 1380 字节数据报并全部收回；TCP 基准在回环连接上完成一次往返；定时轮在 1、64、1024、10000 个会话下各执行一次 upsert 与过期扫描。

#### 复现

```sh
cargo bench -p mpath-hio --bench hio_hotpath
```


