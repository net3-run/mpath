# 決定論的ネットワークとNATエミュレータ

`mpath-sim` はマルチパスプロトコルを純粋なメモリ内で動作させます。仮想クロックが離散イベントを進め、9状態のNATゲートウェイがマッピングとフィルタリングを決定し、リンクは設定に応じて遅延・パケットロス・レート制限を課します。同一のコードで数分級のWANシナリオをミリ秒で実行でき、結果は再現可能です。

実NICにバインドせず、非同期ランタイムにも依存しません。`SimWorld` を通じてノード、socket、リンク、ホールパンチングホストを公開し、ユニットテストやリグレッションテストから直接駆動できます。

## 使用方法とインターフェース

```rust
//! 決定論的仮想ネットワーク内でハンドシェイクを完了し、1本のフローを転送するデモ。

use std::{error::Error, io, net::Ipv4Addr, slice::from_ref, time::Duration};

use bytes::Bytes;
use mpath_core::{MpConfig, MpSession, Role, StreamClass};
use mpath_link::{LinkCaps, LinkKind};
use mpath_nat::NatType;
use mpath_sim::{LinkProfile, SimWorld, drive_session_pair};

fn main() -> Result<(), Box<dyn Error>> {
  // 固定シードによりパケットロス、ジッタ、タイミングが完全に再現可能になる
  let world = SimWorld::new(0x2026_1201);
  let profile = LinkProfile {
    prop_delay: Duration::from_millis(40),
    ..Default::default()
  };
  let cli_node = world.add_node(NatType::FullCone, Ipv4Addr::new(198, 51, 100, 1), profile);
  let srv_node = world.add_node(
    NatType::OpenInternet,
    Ipv4Addr::new(198, 51, 100, 2),
    profile,
  );

  // 仮想 socket をバインドし、サーバー側のパブリックアドレスを取得する
  let cli_link = world.bind_socket(cli_node, false, 40000)?;
  let srv_link = world.bind_socket(srv_node, false, 41000)?;
  let srv_addr = world.node_pub_addr(srv_node, LinkKind::UdpV4, 41000);

  let now = world.now();
  let mut cli = MpSession::new(Role::Client, MpConfig::default(), vec![40000], now)?;
  let mut srv = MpSession::new(Role::Server, MpConfig::default(), vec![41000], now)?;
  cli.add_path_with_caps(0, srv_addr, LinkCaps::NONE, now)?;

  // 双方のハンドシェイクが完了するまで、2 ms ずつ仮想時間を進める
  let step = Duration::from_millis(2);
  while !cli.is_active() || !srv.is_active() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("handshake timeout").into());
    }
  }

  // 1本のフローを送信して対端で読み取り、最後に FIN を付けて終了する
  let stream = cli.open_stream(StreamClass::Highspeed, true);
  cli.queue_send(stream, Bytes::from_static(b"hello mpath-sim"))?;
  cli.finish_stream(stream)?;

  let mut got = Vec::new();
  while got.is_empty() {
    drive_session_pair(
      &world,
      &mut cli,
      &mut srv,
      from_ref(&cli_link),
      from_ref(&srv_link),
      step,
    );
    while let Some(chunk) = srv.poll_chunk() {
      got.extend_from_slice(&chunk.data);
    }
    if world.elapsed() > Duration::from_secs(10) {
      return Err(io::Error::other("transfer timeout").into());
    }
  }
  println!("仮想時間 {:?} で {} バイト受信", world.elapsed(), got.len());
  Ok(())
}
```

完全なコードは [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-sim/examples/basic.rs) を参照してください。

### `SimWorld`

`SimWorld::new(seed)` はクローン可能なワールドハンドルを作成します。同じシードと同じ操作列からは同じ結果が得られます。

- `add_node` / `add_node_with_nat`：ノードおよびNATの挙動を追加し、ノードIDを返します。
- `bind_socket` / `bind_socket_with_mtu`：ノード上に仮想UDPまたはTCP socketをバインドします。
- `node_pub_addr`：ノードのNATマッピング後のパブリックアドレスを取得します。
- `set_node_profile` / `set_socket_profile`：リンクパラメータを置き換えます。
- `set_blackout` / `set_socket_blackout`：リンクの途絶をシミュレートします。
- `rebind_nat`：ノードのパブリックIPを変更し、ローミングシナリオを再現します。
- `node_stat`：累計の送受信量、パケットロス、ECNのカウントを読み取ります。
- `now` / `elapsed` / `advance_by` / `step`：仮想時間を進めます。
- `enable_pcap` / `take_pcap`、`enable_trace` / `take_trace`：パケットキャプチャとパケットごとのヘッダトレース。

### `LinkProfile`

単方向リンクの物理的特性とキャリア特性を記述します。デフォルト値は20 msのクリーンなリンクです：

- `prop_delay`、`jitter`：伝搬遅延と一様ジッタ。
- `bw_bps`、`queue_byte_cap`：DropTailのボトルネック帯域幅とキューの上限。
- `policer_bps`、`policer_burst_byte`、`policer_peak_bps`、`policer_peak_burst_byte`、`policer_ecn`：単一レートまたはデュアルレートのトークンバケット。パケットを破棄することも、ECNを付与することもできます。
- `loss_ppm`、`ge_enter_ppm`、`ge_stay_ppm`：独立パケットロスとGilbert-Elliottバーストロス。
- `reorder_ppm`、`reorder_delay`、`heavy_tail_ppm`、`heavy_tail_delay`：並べ替えとヘビーテールな遅延スパイク。
- `ack_compress_span`：小さなACKをまとめます。
- `blackout`、`block_udp`、`mtu`：リンク途絶、UDPのみの遮断、パスMTUブラックホール。
- `codel_target`、`codel_interval`、`codel_ecn`：CoDelによるアクティブキュー管理。
- `tcp_rto`：信頼性TCPキャリアでセグメント損失が発生した後の再送待ち時間。

`SimLinkStat` は方向ごとの送受信バイト数・パケット数、およびランダム・キュー・トークンバケット・NAT・MTU・CoDel・ブラックホールなどのパケットロス原因、ECNマーク、TCP再送カウントを集計します。

### `SimNat`

`SimNat` は `NatType` に従って振り分ける実状態管理のゲートウェイです。コーンナットではエンドポイント非依存のマッピングを維持し、対称NATでは宛先タプルごとにポートを割り当て、それぞれエンドポイント非依存・アドレス依存・ポート依存のインバウンドフィルタリングを実装します。`with_port_range` でマッピングポート空間を狭めたり広げたりでき、ハード対称シナリオの生成に使えます。

### セッションの駆動

- `drive_session_pair(world, cli, srv, cli_link_li, srv_link_li, step)`：1組のセッションの送受信とタイマーを進めます。
- `drive_flow_li(world, flow_li, step)`：複数の `SimFlow` を同時に進め、同じボトルネックノードを共有します。
- `run_pair(world, future_a, future_b, max_sim_dur)`：仮想時間上で2つのfutureを並行ポーリングします。ホールパンチングなどの非同期フローに適しています。

### ホールパンチングとリレー

`world.host(node_id)` は `SimPunchHost` を返し、`mpath_punch::PunchHost` を実装します。これにより実際のホールパンチング戦略をシミュレーションノード上で動作させられます。`SimControlPair::new(world, ep_a, ep_b, one_way)` は伝搬遅延付きの制御チャネルを1組生成し、`ControlChannel` と `PunchSignal` の両方を実装します。

`RelayLink::new(inner, relay_addr, peer_addr, channel)` は任意のリンクに4バイトの `ChannelData` ヘッダを付与し、チャネルごとにリレートラフィックを多重化します。`RelayQueue::push_drop_oldest` と `PushOutcome` は有界キューと破棄ポリシーを提供し、`ChannelDataHdr` はヘッダのエンコード・デコードを担います。

### パケットキャプチャとトレース

`PcapWriter` はlibpcap形式で書き出せるため、Wiresharkでの検査に便利です。`SimPacketTrace` は送信済みの各メッセージについてノード、パケット種別、シーケンス番号、長さを記録し、オーバーヘッドやFEC比率の検証に使えます。

### 関連クレート

- [mpath-core](https://atomgit.com/net3/mpath/tree/main/mpath-core)：テスト対象の sans-I/O セッション。
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：リンクとバッファの抽象化。
- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT 型の定義。
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：シミュレートされたホスト上で NAT トラバーサル戦略を実行。
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：同一セッションを実際のランタイムで実装したもの。
