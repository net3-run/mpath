# 基于 hio 的多路径传输适配层

`mpath-hio` 把 sans-I/O 的 [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) 會話接到 [hio](https://atomgit.com/net3/hio) 運行時。

一個 reactor 任務持有會話狀態，若干收發任務驅動底層鏈路，跨執行緒調用方透過有界的分片句柄與 reactor 通信。本 crate 只做適配：零複製頁池、UDP/TCP 載體、共享埠多路複用與打洞宿主，不重複實現 hio 的運行時與調度。

## 效能對比

${ ./bench/overview.md }

## 使用與介面

```rust
//! 示範在 hio 運行時上建立雙鏈路 UDP 多路徑會話並傳輸一條流。

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // 伺服器端在埠 0 上繫結兩條 UDP 鏈路，accept 後才真正佔埠
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // 用戶端繫結同址兩條鏈路，並以伺服器端實際位址建立對稱的兩條路徑
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // 開啟一條有序高速流，發送後立即帶 FIN 關閉寫方向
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
    println!("收到 {} 位元組", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

完整程式碼見 [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs)。

### `SlabPage` 與 `LocalSlabPool`

`SlabPage` 是來自執行緒本機 arena 的可重用頁，`SLAB_CAP` 為 2 KiB。它實現 `mpath_link::OwnedBuf`，並用頭部游標記錄預留空間：

- `clear` / `copy_from` / `try_copy_from`：重用同一塊記憶體重寫內容。
- `reserve_head` / `advance` / `unadvance`：在鏈路上原地加頭、去頭，不搬移載荷。
- `prepare_for_rx` / `prepare_len`：接收前整理長度與可寫區間。

`LocalSlabPool::new(prealloc)` 預分配 arena，`take` 取預設頁，`take_for(cap)` 取能容納 `cap` 的最小頁，`SlabPage` 隨 `Drop` 立即歸還池中，`trim_idle_rss` 在閒置時把實體頁還給系統。

### UDP 與 TCP 載體

`HioUdpLink` 包裝一個調優後的 UDP socket，實現 `AsyncLink<SlabPage>`：

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`：單 socket 或順序埠池。
- `bind_reuse_port`：為多核 worker 共享同一埠，交由核心依流分發。
- 建構時探測 GSO 與 Linux `UDP_GRO`；`with_mtu` 覆蓋通告的路徑 MTU。
- `set_ttl` 設定 IPv4 TTL 或 IPv6 跳數，`set_ecn` 切換出站 ECN 標記。

`TcpLink` 提供 `[u16_be 長度 | 負載]` 分幀的可靠流，宣告 `LinkCaps::RELIABLE_STREAM` 並透過 2 位元組預留標頭與 `hio::buf::ByteBufMut` 支援零拷貝分幀收發（另提供 `recv_frame_bytes_mut` 直接切出可控 `BytesMut` 幀）。`connect` 建鏈，`connect_reuse` 與 `sim_open_reuse` 支援 TCP 同時開啟，`TcpListener::bind` 與 `accept` 接受連線。`TcpError` 與 `TcpResult` 彙總錯誤。

### `HioMpConn` 與 `HioMpListener`

`HioMpConn` 是單會話連線句柄，底層 reactor 持續執行直到關閉：

- `connect(link_li, peer_addr_li, cfg)`：用戶端撥號，路徑依 `(link, peer_addr)` 成對建立。
- `listen(link_li, cfg)`：伺服器端在已繫結鏈路上建會話。
- `from_punched(role, path_li, cfg)`：直接使用打洞得到的 `PunchedPath`，保持本機與遠端一一对應。
- `handle()`：取得跨核心 worker 的 `&MpShardHandle`。
- `local_addr_li()`：底層鏈路繫結位址。
- `path_adder()` / `add_punched_path` / `add_punched_path_li`：向執行中的會話熱加入路徑。
- `path_delivered_li()` / `path_rx_byte_li()`：逐路徑累計 acked / RX 位元組。
- `telemetry()`：非持有 telemetry 讀取句柄。
- `into_handle()`：消費句柄，取走 `MpShardHandle` 以跨執行緒移動。

`HioMpListener::plan(addr, port_cnt, cfg)` 只記錄繫結計畫，`accept` 時在 hio 運行時內繫結埠並回傳伺服器端 `HioMpConn<HioUdpLink>`；`plan_addr_li` 可重用指定位址。

### 共享會話句柄 `MpSessionHandle`

`HioMpConn` 與 `MuxSessionHandle` 都透過 `Deref` 重用 `MpSessionHandle`，流、資料報、握手與統計方法只實現一次：

- `open_stream` / `send` / `recv`：可靠流。
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`：不可靠資料報。
- `close`：優雅關閉。
- `wait_established` / `is_established`：等待或查詢握手完成。
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：統計與路徑快照。
- `handle()`：取得 `MpShardHandle`。

### `MpShardHandle`

跨核心協程與 reactor 之間的有界句柄，支援 `send` / `recv` / `try_send` / `try_recv`、`open_stream`、`set_stream_class`、`switch_cc`、資料報收發與 `close`。它避免把 `Rc<RefCell<_>>` 會話狀態帶出 reactor 執行緒。

### `HioMpMux` 與 `MuxSessionHandle`

`HioMpMux` 依混淆會話 ID 重用共享 UDP 埠與一個 TCP 監聽埠：

- `new(udp_li, tcp_listener_li)`：啟動單執行緒多路複用器。
- `register(key, cfg)`：以 `ObfsKey` 註冊會話，回傳 `MuxSessionHandle`。
- `attach_udp_link` / `attach_tcp_link`：把漫遊或回退載體掛到既有會話。
- `unregister`、`has_session`、`session_cnt`、`udp_addr_li`、`udp_port_li`、`tcp_port_li`：管理面查詢。
- `send_punch`：從共享 UDP socket 發出已混淆的打洞探測包。
- `dial_mux_tcp`：向對端共享 TCP 監聽埠撥號並完成驗證。

`MuxSessionHandle` 是 `HioMpMux` 內註冊的單會話句柄：

- `session_id()`：註冊會話編號。
- `path_cnt()`：經複用器登記的目前路徑數。
- 其餘流、資料報、握手與統計方法透過 `Deref` 重用 `MpSessionHandle`。

`mux_driver_cfg`、`mux_runtime_builder` 與 `tcp_rx_cap` 給出伺服器端推薦設定。

### 打洞宿主

`HioPunchHost` 實現 [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) 的 `PunchHost`，提供 UDP 繫結、埠池、TCP 同時開啟、睡眠與時鐘，使打洞策略可直接執行在真實 socket 上。

`ObfsPunchHost::new(key, dir_client)` 在其上再包一層 [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)，讓所有打洞策略在混淆鏈路上透明運作；`new_aead256` 使用方向性 AES-256-GCM 金鑰。

### 相關 crate

- [hio](https://atomgit.com/net3/hio)：底層完成式非同步運行時與 socket。
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：多路徑協議狀態機。
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：鏈路抽象與緩衝 trait。
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：混淆與 AEAD 包裝。
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：打洞策略與協調。

## 效能評測明細

${ ./bench/detail.md }
