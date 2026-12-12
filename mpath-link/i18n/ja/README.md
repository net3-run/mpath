# 実行時データグラムリンク

トランスポート層向けに、ソケット実装から分離したリンクモデルを定義する：`LinkAddr` / `LinkMeta` はアドレス、MTU、能力を記述し、`AsyncLink` / `OwnedBuf` は所有権を返却する形式の非同期送受信を記述する。

マルチパスエンジンは `LinkAddr` に基づいてリンクを選択し、`LinkCaps` に基づいてバッチ処理、GSO、ECN、MTU 探査を決定する。基盤が UDP、TCP、リレー、あるいはメモリループバックのいずれかであるかを理解する必要はない。

ワイヤフォーマットは [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) で実装されている。非同期ドライバは [hio](https://atomgit.com/net3/hio) と連携可能である。

## 使用法とインターフェース

```rust
//! `LinkAddr` と `LinkMeta` の構築および双方向のエンコード・デコードのデモ。

use std::net::SocketAddr;

use mpath_codec::{Decode, Encode, Reader, Writer};
use mpath_link::{LinkAddr, LinkCaps, LinkId, LinkKind, LinkMeta};

fn main() -> aok::Result<()> {
  let sa: SocketAddr = "127.0.0.1:60000".parse()?;
  let addr = LinkAddr::from_socket_addr(sa);

  // エンコード後、同一バッファからデコードすると、アドレスは完全に復元される。
  let mut buf = [0u8; 64];
  let len = {
    let mut w = Writer::new(&mut buf);
    addr.encode(&mut w)?;
    w.position()
  };
  let mut r = Reader::new(&buf[..len]);
  let back = LinkAddr::decode(&mut r)?;
  assert_eq!(back.to_socket_addr()?, sa);

  // リンクをバインドする際、静的なメタ情報を一度に記入する。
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

### `LinkAddr` と `LinkMeta`

`LinkAddr` は統一レイアウトで各種リンクアドレスを表現する：`kind`、`port_hint`、16 バイトの `ip`（IPv4 は `::ffff:a.b.c.d` として格納）と `scope_id`。固定長で `ADDR_WIRE_LEN` バイトにエンコードされる。

`unspec(kind)` はプレースホルダーアドレスを生成する。`loopback_v4(port)` はテストやループバックのベンチマーク用に `127.0.0.1` の IPv4 ループバックリンクアドレスを構築する。`from_socket_addr` / `from_tcp_addr` は `SocketAddr` から構築する。`to_socket_addr` は UDP/TCP アドレスに対してのみ結果を返す。`is_v4_mapped` は IPv4 マッピングプレフィックスの有無を判断する。

`is_public_ipv4` / `is_public_ipv6` / `is_public_ip` はアドレスがグローバルにルーティング可能かを判断する。プライベートネットワーク、CGNAT、Fake-IP、ループバック、リンクローカル、ドキュメント用アドレスは除外される。`mpath-pubip` と `mpath-doh` もこの判定ロジックを共有する。

`LinkMeta` はバインド後に変更されない記述情報である：リンク番号 `id`、タイプ `kind`、能力 `caps`、1 パケットあたりの上限 `mtu`、GSO の最大セグメント数 `gso_max_seg`、ローカルアドレス `local`。

### 任意の IP エンコード・デコード

`encode_opt_ip(ip, w)` / `decode_opt_ip(r)` は 1 バイトのファミリー識別子（`0` / `4` / `6`）+ 4/16 バイトのアドレスで IPv4/IPv6 エンドポイントを任意にエンコードする。`bbb` と `msync` の制御プレーンメッセージで再利用される。

### `LinkKind` と `LinkCaps`

`LinkKind` は `UdpV4` / `UdpV6` / `UdpDual`、`TcpV4` / `TcpV6` / `TcpDual`、`Relay`、`Overlay`、`InMemory`、`Custom` をカバーする。`is_udp` / `is_tcp` / `is_socket` は分岐判定に用いる。

`LinkCaps` は `u16` 型の能力ビット：

- `BATCH_SEND` / `BATCH_RECV`：バッチ送受信。
- `GSO` / `GRO`：送信セグメント・オフロードと受信アグリゲーション。
- `ECN`：ECN マークの読み書きが可能。
- `IPV6`：IPv6 リンク。
- `LOCAL_ONLY`：ローカルでのみ利用可能。
- `RELIABLE_STREAM`：信頼性の高い順序付きストリームキャリア。パケットレベルの再送と輻輳制御をスキップする。
- `MULTIPLEX_RELAY`：リレー・マルチプレックス・フレームフォーマット。
- `MAY_FRAGMENT`：非分割を保証できないため、上位層への MTU 探査をスキップする。

### `RxMeta`

受信完了時のメタ情報：`len`（有効バイト数）、`src`（送信元アドレス）、`gso_seg`（アグリゲートされたセグメント数）、`ecn`（ECN ビット）、`head`（プレーンテキストの開始オフセット）、`buf_idx`（スロットインデックス）。`plain` はオフロード情報なしのデフォルト値を構築する。

### `AsyncLink` と `OwnedBuf`

`OwnedBuf` はプール化バッファの所有権を抽象化したものである：`as_slice` / `as_mut_slice`、`clear`、`copy_from`、`try_copy_from`（容量不足時は `false` を返す）、`truncate`、`capacity`、そして任意の `headroom` / `reserve_head` / `advance` / `unadvance` / `prepend` を提供する。`Vec<u8>` はすでにこの trait を実装している。

`AsyncLink<B: OwnedBuf>` は実行時とバインドせず、返される future に `Send` 制約を付けない：

- `meta`：`&LinkMeta` を返す。
- `send_to(dst, buf)` / `recv_from(buf)`：送受信後にバッファを返却し、`(結果, buf)` を返す。
- `recv_meta_from(buf)`：`RxMeta` を付帯して受信する。`recv_meta_bytes` は直接 `BytesMut` に受信し、サポートされないバックエンドでは `Unsupported` を返す。
- `try_send_to` / `try_recv_from` / `try_send_gso_vectored` / `try_send_mmsg` / `try_recv_mmsg`：非ブロッキングの高速パス。`None` は `WouldBlock` または非対応を示す。
- `tx_headroom` / `seal_tx_buf` / `send_prepared_to`：ヘッダー領域を確保し、その場でカプセル化して、準備済みのバッファを送信する。
