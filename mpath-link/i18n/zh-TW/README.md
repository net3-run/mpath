# 無運行時數據報鏈路

為傳輸層定義與套接字實現解耦的鏈路模型：`LinkAddr` / `LinkMeta` 描述地址、MTU 與能力，`AsyncLink` / `OwnedBuf` 描述歸還所有權式的異步收發。

多路徑引擎按 `LinkAddr` 選擇鏈路，按 `LinkCaps` 決定批處理、GSO、ECN 與 MTU 探測，不需要了解底層是 UDP、TCP、中繼還是記憶體迴環。

線格式由 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 實現；異步驅動可對接 [hio](https://atomgit.com/net3/hio)。

## 使用與介面

```rust
//! 示範構造並往返編解碼 `LinkAddr` 與 `LinkMeta`。

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // 編碼後從同一緩衝區解碼，地址應完全還原
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // 綁定鏈路時一次填寫靜態元資訊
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

### `LinkAddr` 與 `LinkMeta`

`LinkAddr` 用統一佈局表示各種鏈路地址：`kind`、`port_hint`、16 位元組 `ip`（IPv4 存為 `::ffff:a.b.c.d`）與 `scope_id`，定長編碼為 `ADDR_WIRE_LEN` 位元組。

`unspec(kind)` 產生佔位地址；`loopback_v4(port)` 構造 `127.0.0.1` 的 IPv4 迴環鏈路地址，供測試與迴環基準使用；`from_socket_addr` / `from_tcp_addr` 從 `SocketAddr` 構造；`to_socket_addr` 只對 UDP/TCP 地址返回結果；`is_v4_mapped` 判斷 IPv4 映射前綴。

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` 判斷地址是否全球可路由，排除私有網段、CGNAT、Fake-IP、迴環、鏈路本地與文件地址；`mpath-pubip` 與 `mpath-doh` 複用這套判斷。

`LinkMeta` 是綁定後不再變化的描述：鏈路編號 `id`、類型 `kind`、能力 `caps`、單包上限 `mtu`、GSO 最大分段數 `gso_max_seg` 與本地位址 `local`。

### 可選 IP 編解碼

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` 用 1 位元組族標記（`0` / `4` / `6`）+ 4/16 位元組地址編碼可選 IPv4/IPv6 端點，供 `bbb` 與 `msync` 的控制面報文複用。

### `LinkKind` 與 `LinkCaps`

`LinkKind` 涵蓋 `UdpV4` / `UdpV6` / `UdpDual`、`TcpV4` / `TcpV6` / `TcpDual`、`Relay`、`Overlay`、`InMemory` 與 `Custom`；`is_udp` / `is_tcp` / `is_socket` 用於分支。

`LinkCaps` 是 `u16` 能力位：

- `BATCH_SEND` / `BATCH_RECV`：批量收發。
- `GSO` / `GRO`：傳送分段解載與接收聚合。
- `ECN`：可讀寫 ECN 標記。
- `IPV6`：IPv6 鏈路。
- `LOCAL_ONLY`：僅本機可用。
- `RELIABLE_STREAM`：可靠有序流載體，跳過包級重傳與擁塞控制。
- `MULTIPLEX_RELAY`：中繼複用幀格式。
- `MAY_FRAGMENT`：無法保證不分片，跳過向上 MTU 探測。

### `RxMeta`

接收完成元資訊：`len` 有效位元組數、`src` 對端地址、`gso_seg` 聚合分段數、`ecn` ECN 位、`head` 明文起始偏移與 `buf_idx` 槽位索引。`plain` 構造無解載資訊的預設值。

### `AsyncLink` 與 `OwnedBuf`

`OwnedBuf` 是池化緩衝的所有權抽象：`as_slice` / `as_mut_slice`、`clear`、`copy_from`、`try_copy_from`（容量不足返回 `false`）、`truncate`、`capacity`，以及可選的 `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend`。`Vec<u8>` 已實現該特徵。

`AsyncLink<B: OwnedBuf>` 不綁定運行時，返回的 future 不帶 `Send` 約束：

- `meta`：返回 `&LinkMeta`。
- `send_to(dst, buf)` / `recv_from(buf)`：收發後歸還緩衝，返回 `(結果, buf)`。
- `recv_meta_from(buf)`：附帶 `RxMeta`；`recv_meta_bytes` 直接收進 `BytesMut`，不支援的後端返回 `Unsupported`。
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`：非阻塞快路徑，`None` 表示 `WouldBlock` 或不支援。
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`：預留頭部、原地封裝與傳送已備好的緩衝。
