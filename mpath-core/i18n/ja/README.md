# 多路径可靠传输协议

`MpSession` は I/O なしのマルチパス確実転送ステートマシンです。呼び出し側が受信したデータグラムと `Instant` を入力し、送信待ちデータグラムを出力します。ハンドシェイク、パスごとの独立したパケット番号空間、パス跨ぎ選択的再送、ストリームスケジューリング、輻輳制御はすべてステートマシン内で完結します。

同じセッションではストリームごとに `Control` / `Highspeed` / `Smooth` の送信チャネルを選択でき、各パスは高速チャネルとスムースチャネルの 2 つの輻輳制御チャネルを維持します。パスは追加・引退・インプレース引き継ぎ・再バインドが可能で、複数 NIC、ローミング、フェールオーバーに対応します。

コアは非同期ランタイムに依存しません。ワイアフォーマットは [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) を、輻輳アルゴリズムは [mpath-cc](https://atomgit.com/net3/mpath/tree/main/mpath-cc) を再利用し、非同期ドライバは [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) と [hio](https://atomgit.com/net3/hio) を参照してください。

## パフォーマンス

${ ./bench/overview.md }

## 使用とインターフェース

```rust
//! メモリ内的ループバックキュー上でランタイム非依存の 2 つの `MpSession` 端点を構築し、データをやり取りするデモ。

use std::{
  collections::VecDeque,
  time::{Duration, Instant},
};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, SessionState, StreamClass, wire::CloseReason};
use mpath_link::{LinkAddr, LinkCaps};

fn pump(src: &mut MpSession, dst: &mut MpSession, src_addr: LinkAddr, now: Instant) {
  // 本ラウンドの送信待ちデータグラムを取得し、パケット単位で相手側に渡し
  let mut q = VecDeque::new();
  src.poll_transmit(now, &mut |_, buf| {
    q.push_back(buf.to_vec());
    buf.len()
  });
  while let Some(pkt) = q.pop_front() {
    if dst.path_cnt() == 0 && (dst.role() == Role::Server || dst.is_known_peer(src_addr)) {
      let _ = dst.add_path_with_caps(0, src_addr, LinkCaps::NONE, now);
    }
    let _ = dst.on_datagram(0, &pkt, now);
  }
}

fn main() -> aok::Result<()> {
  let mut now = Instant::now();
  let cli_addr = LinkAddr::loopback_v4(40001);
  let srv_addr = LinkAddr::loopback_v4(40002);

  // サーバー側でローカルポートを事前設定し、クライアント側がサーバーパスを能動的に追加
  let mut server = MpSession::new(Role::Server, MpConfig::default(), vec![40002], now)?;
  let mut client = MpSession::new(Role::Client, MpConfig::default(), vec![40001], now)?;
  client.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // ハンドシェイクを往復し、双方が Active 状態になるまで繰り返す
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if client.state() == SessionState::Active && server.state() == SessionState::Active {
      break;
    }
    now += Duration::from_millis(2);
  }

  // 高速度・順序保証ストリームを開き、書き込み後にクローズ
  let stream_id = client.open_stream(StreamClass::Highspeed, true);
  client.queue_send(stream_id, Bytes::from_static(b"hello mp"))?;
  client.finish_stream(stream_id)?;

  // 相手側の再構成をドライブし、完全なチャンクを取得
  for _ in 0..10 {
    pump(&mut client, &mut server, cli_addr, now);
    pump(&mut server, &mut client, srv_addr, now);
    if let Some(chunk) = server.poll_chunk() {
      assert_eq!(chunk.data.as_ref(), b"hello mp");
      break;
    }
    now += Duration::from_millis(2);
  }

  client.close(CloseReason::Normal, now);
  pump(&mut client, &mut server, cli_addr, now);
  Ok(())
}
```

### `MpSession`

`new(role, cfg, local_port_li, now)` でセッションを作成します。`state`、`role`、`conv`、`is_active`、`is_closed`、`peer_caps`、`peer_mtu` で接続状態を照会できます。

データ入力として `on_datagram(path_id, &[u8], now)` とゼロコピーの `on_datagram_bytes(path_id, Bytes, now)` を用意し、戻り値は消費バイト数です。データ出力として `poll_transmit(now, &mut FnMut(path_id, &[u8]) -> usize)` を使用するか、`TxSink` の `poll_transmit_into` で呼び出し側のバッファプールのインプレース書き込みを行えます。`next_timer(now)` は次にドライブが必要になる時刻を返します。

ストリームインターフェース：`open_stream(class, ordered)` でストリームを作成、`queue_send` / `queue_send_or_return` で書き込み、`finish_stream` で送信終了、`poll_chunk` で `Chunk { stream, data, fin }` を取得、`set_stream_class` でアクティブストリームのチャネルをインプレースで切り替えられます。

セッションレベルの非信頼データグラムは `max_datagram_payload`、`queue_datagram` と `poll_datagram` で扱います。

### パス管理

`add_path` / `add_path_with_caps` / `add_path_with_meta` でパスを追加し、パス番号を返します。`add_path_with_meta` はアドレスファミリに応じて初期 MTU とプロブ上限を選択します：IPv4 は 1340 バイトから開始・上限 1472、IPv6 は 1200 バイトから開始・上限 1452、ジャイアントフレーム対応で最大 8972 まで。`MAY_FRAGMENT` フラグ付き時は上方向プロブをスキップし、フラグメント非対応の場合は `on_path_emsgsize` でゼロ RTT により上限を狭め、その後台地幅と早期停止ステップで上方向に探索します。小パケットは正常だが大パケットが連続してロスを検知した場合はブラックホールと判定し、1200 に低下させた後、3 秒・8 秒・15 秒・30 秒のバックオフで再プロブします。

- `add_path_at` で新リンクが引退スロットをインプレースで引き継ぎ、ラインパケット番号状態を保持します。
- `retire_path` / `retire_stale_path` で指定パスまたは長時間応答のないパスを引退し、`free_path_slot_cnt` で回収可能なスロット数を照会します。
- `rebind_path` でアドレス変更後に相手側を再バインドし、`find_rebind_path` で再バインド可能なパスを検索します。
- `on_path_lost` でパス喪失をマークし、`drain_path` でインフライトパケットを排出後にクローズします。
- `register_peer_addr` / `is_known_peer` で許可される相手側アドレスを管理し、`observed_addr` / `announce_observed_addr` で NAT 観測アドレスを扱います。

### ストリーム、輻輳、データグラム

`StreamClass` は `Control`（シグナリングとディレクトリ）、`Highspeed`（フォアグラウンド・バッチ）、`Smooth`（バックグラウンド・低レイテンシ）に分類します。スケジューリング優先順位は `Control > Highspeed > Smooth` であり、`Smooth` はスタベーション防止の下限を確保します。`set_congestion_mode(mode, now)` で全非信頼パスの `mpath-cc` モードを切り替えます。

`PathState` は `Probe`、`Active`、`Standby`、`Draining`、`Closed` であり、`is_live` でトラフィックの処理がまだ可能かを判定します。`CloseReason` は正常クローズ、タイムアウト、ビジー、プロトコルエラー、拒否、バージョン不一致、セッション不一致などを区別します。

### 観測

`stats()` が `SessionStats` を返し、状態、セッション番号、パス数、アクティブパス数、ウィンドウとインフライトバイト、デリバリーレートとペーシングレート、最小 `srtt`、最大キューイング遅延、最悪パケットロス率、再送パケット数、受信バッファと送信キューを含みます。

`path_stat_into(&mut Vec<PathStat>)` でパスごとのスナップショットを埋め込み、フィールドは `link_idx`、`slot`、`state`、`reliable`、`ipv6`、`remote`、`srtt_us`、`loss_ppm`、`cwnd`、`inflight`、`delivered`、`rx_byte`、`mtu` を含みます。`path_bind`、`path_mtu`、`path_srtt`、`path_delivered`、`path_rx_byte` で個別項目の照会が利用できます。

### ワイアフォーマットと FEC

`wire` モジュールは 11 バイトの包头、組み合わせて使用可能なフレーム、`AckFrame` / `SackRange`、`Hello` / `HelloAck`、`CloseReason` と `PacketKind` などの型をエクスポートし、セッション外でもパケットの構築や検査が可能です。

`fec` モジュールは `FecEncoder`、`FecDecoder` と `FecParityFrame` をエクスポートし、セッション外でグループ化フォワードエラーコレクションを提供します。`MpConfig` の `fec_group_len` と `fec_parity_cnt` がセッション内の既定比率を制御します。

### 設定

| フィールド                         | 既定値         | 意味                                 |
| ---------------------------------- | -------------- | ------------------ |
| `mtu_base` / `mtu_max`             | 1340 / 1472    | 初期と上限 MTU                       |
| `init_wnd` / `max_wnd`             | 4 MiB / 64 MiB | セッションウィンドウ                 |
| `path_max`                         | 32             | パス上限                             |
| `ack_delay` / `ack_every_pkt`      | 4 ms / 16      | 遅延 ACK と頻度低下確認              |
| `keepalive` / `idle_timeout`       | 15 s / 60 s    | キープアライブとアイドルタイムアウト |
| `fec_group_len` / `fec_parity_cnt` | 8 / 0          | FEC グループとパリティパケット数     |
| `cc`                               | 既定           | パス輻輳制御設定                     |

## パフォーマンス評価明細

${ ./bench/detail.md }
