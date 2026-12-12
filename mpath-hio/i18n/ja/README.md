# hio ベースのマルチパストランスポートアダプテーション層

`mpath-hio` は sans-I/O の [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core) セッションを [hio](https://atomgit.com/net3/hio) ランタイムに接続します。

1 つの reactor タスクがセッション状態を持ち、複数の送受信タスクが下位リンクを駆動し、スレッド横断の呼び出し元は有界なシャードハンドルを通じて reactor と通信します。本 crate はアダプテーションのみを担当します：ゼロコピーページプール、UDP/TCP キャリア、共有ポートのマルチプレクシング、パングホスト。hio のランタイムとスケジューリングの再実装は行いません。

## パフォーマンス比較

${ ./bench/overview.md }

## 使用法とインターフェース

```rust
//! hio ランタイム上でデュアルリンク UDP マルチパスセッションを確立し、1 つのストリームを転送するデモ。

use std::{error::Error, io, net::SocketAddr, time::Duration};

use bytes::Bytes;
use hio::Runtime;
use mpath_core::{MpConfig, StreamClass};
use mpath_hio::{HioMpConn, HioMpListener, HioUdpLink};

fn main() -> Result<(), Box<dyn Error>> {
  Runtime::new()?.block_on(async {
    let bind: SocketAddr = "127.0.0.1:0".parse()?;

    // サーバー側はポート 0 で 2 本の UDP リンクをバインドし、accept 後に初めてポートを実際に占有する
    let server = HioMpListener::plan(bind, 2, MpConfig::default())
      .accept()
      .await?;

    // クライアント側は同一アドレスで 2 本のリンクをバインドし、サーバーの実際アドレスで対称の 2 つのパスを確立する
    let client = HioMpConn::connect(
      HioUdpLink::bind_pool(bind, 2)?,
      server.local_addr_li(),
      MpConfig::default(),
    )?;

    client.wait_established(Duration::from_secs(5)).await?;
    server.wait_established(Duration::from_secs(5)).await?;

    // 1 本のオーダード・ハイスピードストリームを開き、送信直後に FIN を付して書き込み方向をクローズする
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
    println!("{} バイトを受信しました", chunk.data.len());

    client.handle().close().await?;
    server.handle().close().await?;
    Ok(())
  })
}
```

完全なコードは [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-hio/examples/basic.rs) を参照してください。

### `SlabPage` と `LocalSlabPool`

`SlabPage` はスレッドローカル arena 由来の再利用可能なページで、`SLAB_CAP` は 2 KiB です。`mpath_link::OwnedBuf` を実装し、ヘッドカーソルで予約空間を記録します：

- `clear` / `copy_from` / `try_copy_from`：同一メモリブロックを再利用して内容を再書込み。
- `reserve_head` / `advance` / `unadvance`：リンク上でインプレースにヘッダーを付加・除去し、ペイロードは移動しない。
- `prepare_for_rx` / `prepare_len`：受信前に長さと言書区間を整備。

`LocalSlabPool::new(prealloc)` は arena を事前確保し、`take` は既定のページを取得し、`take_for(cap)` は `cap` を収容できる最小のページを取得し、`SlabPage` は `Drop` 時に直ちにプールへ返却され、`trim_idle_rss` はアイドル時に物理ページをシステムへ返却する。

### UDP と TCP キャリア

`HioUdpLink` はチューニング済みの UDP socket をラップし、`AsyncLink<SlabPage>` を実装します：

- `bind` / `bind_with_id` / `bind_pool` / `bind_addr_li`：単一 socket またはシーケンシャルポートプール。
- `bind_reuse_port`：マルチコア worker が同一ポートを共有し、カーネルがフロー単位でディスパッチ。
- 構築時に GSO と Linux の `UDP_GRO` を検出；`with_mtu` で通告されたパス MTU を上書き。
- `set_ttl` は IPv4 TTL または IPv6 ホップ数を設定、`set_ecn` は送信側 ECN マークを切り替え。

`TcpLink` は `[u16_be 長さ | ペイロード]` 形式のフレーム分割を行う信頼性の高いストリームを提供し、`LinkCaps::RELIABLE_STREAM` を宣言します。また、2バイトの予約ヘッダーとゼロコピーの `BytesMut` を用いてバッファを適応させ、フレームの送受信をサポートします（さらに、`recv_frame_bytes_mut` によって制御可能な `BytesMut` フレームを直接切り出すことも可能です）。`connect` で接続を確立し、`connect_reuse` と `sim_open_reuse` は TCP の同時オープンに対応します。`TcpListener::bind` と `accept` で接続を受信します。`TcpError` と `TcpResult` はエラーをまとめて扱います。

### `HioMpConn` と `HioMpListener`

`HioMpConn` は単一セッションの接続ハンドルで、下位 reactor はクローズまで実行を継続します：

- `connect(link_li, peer_addr_li, cfg)`：クライアント側のダイヤルで、パスは `(link, peer_addr)` のペアとして確立。
- `listen(link_li, cfg)`：サーバー側がバインド済みリンク上でセッションを確立。
- `from_punched(role, path_li, cfg)`：パングで得た `PunchedPath` を直接使用し、ローカルとリモートを 1 対 1 で対応付け。
- `handle()`：コア横断 worker の `&MpShardHandle` を取得。
- `local_addr_li()`：下位リンクのバインドアドレス。
- `path_adder()` / `add_punched_path` / `add_punched_path_li`：実行中セッションへパスをホットアド。
- `path_delivered_li()` / `path_rx_byte_li()`：パスごとの acked / RX バイト累積。
- `telemetry()`：非所有権の telemetry 読み取りハンドル。
- `into_handle()`：ハンドルを消費し、`MpShardHandle` をスレッド横断移動のため取得。

`HioMpListener::plan(addr, port_cnt, cfg)` はバインド計画のみを記録し、`accept` 時に hio ランタイム内でポートをバインドしてサーバー側 `HioMpConn<HioUdpLink>` を返却；`plan_addr_li` では指定アドレスを再利用可能。

### 共有セッションハンドル `MpSessionHandle`

`HioMpConn` と `MuxSessionHandle` はいずれも `Deref` 経由で `MpSessionHandle` を再利用し、ストリーム・データグラム・ハンドシェーク・統計メソッドは一度のみ実装：

- `open_stream` / `send` / `recv`：信頼性ストリーム。
- `send_datagram` / `try_send_datagram` / `recv_datagram` / `try_recv_datagram`：非信頼性データグラム。
- `close`：グレースフルクローズ。
- `wait_established` / `is_established`：ハンドシェーク完了の待機または照会。
- `stats` / `srtt` / `last_recv_at` / `path_stat_into`：統計とパススナップショット。
- `handle()`：`MpShardHandle` を取得。

### `MpShardHandle`

コア横断のコータスクと reactor の間の有界ハンドルで、`send` / `recv` / `try_send` / `try_recv`、`open_stream`、`set_stream_class`、`switch_cc`、データグラムの送受信、`close` をサポートします。`Rc<RefCell<_>>` のセッション状態を reactor スレッド外に持ち出さないようにします。

### `HioMpMux` と `MuxSessionHandle`

`HioMpMux` はオブファビズドセッション ID ごとに共有 UDP ポートと TCP リスニングポートを再利用：

- `new(udp_li, tcp_listener_li)`：シングルスレッド・マルチプレクサを起動。
- `register(key, cfg)`：`ObfsKey` でセッションを登録し、`MuxSessionHandle` を返却。
- `attach_udp_link` / `attach_tcp_link`：ロミングまたはフォールバックキャリアを既存セッションに接続。
- `unregister`、`has_session`、`session_cnt`、`udp_addr_li`、`udp_port_li`、`tcp_port_li`：管理面クエリ。
- `send_punch`：共有 UDP socket からオブファビズドパングプローブパケットを送信。
- `dial_mux_tcp`：リモートの共有 TCP リスニングポートへダイヤルし認証を完了。

`MuxSessionHandle` は `HioMpMux` 内で登録された単一セッションのハンドル：

- `session_id()`：登録セッション番号。
- `path_cnt()`：マルチプレクサ経由で登録済みの現在のパス数。
- その他のストリーム・データグラム・ハンドシェーク・統計メソッドは `Deref` 経由で `MpSessionHandle` を再利用。

`mux_driver_cfg`、`mux_runtime_builder`、`tcp_rx_cap` がサーバー側推奨設定を提示。

### パングホスト

`HioPunchHost` は [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch) の `PunchHost` を実装し、UDP バインド、ポートプール、TCP シミュアルトオープン、スリープと時計を提供することで、パング戦略を実の socket 上で直接実行可能にします。

`ObfsPunchHost::new(key, dir_client)` はその上に [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) をさらにラップし、全パング戦略がオブファビズドリンク上で透過的に動作可能にします；`new_aead256` はディレクショナル AES-256-GCM キーを使用。

### 関連 crate

- [hio](https://atomgit.com/net3/hio)：下位完了型非同期ランタイムと socket。
- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：マルチパスプロトコル状態マシン。
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：リンク抽象化とバッファ trait。
- [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs)：オブファビズドと AEAD ラップ。
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：パング戦略とコーディネーション。

## パフォーマンス評価詳細

${ ./bench/detail.md }
