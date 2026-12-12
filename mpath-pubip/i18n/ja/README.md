# 2重スタック公開IPアドレスとネットワークトポロジー検出

`mpath-pubip` は、マルチパスNATトラバーサル向けに非同期の2重スタック公開IPv4/IPv6検出、マルチソースSTUN挙動分類、BitTorrent IPv6 Mainline DHTコールドスタート、およびクロスプラットフォームの切断再接続監視を提供します。

物理ネットワークインターフェースの公開IPアドレス、オーバーレイネットワークの仮想IPアドレス、およびLANのプライベートIPアドレスを分離します。公開IPアドレスの検出は、複数の異なるASNを持つプロバイダーが法定人数によるコンセンサス投票を行うため、単一ノードによる偽装を防ぎます。オーバーレイネットワークはTailscale/WireGuard/ZeroTierを自動識別し、`docker`、`clash`、および`198.18.0.0/15`を除外します。

## 使用方法とインターフェース

```rust
use std::time::Duration;

use aok::{OK, Void};
use hio::Runtime;
use mpath_pubip::{PubIpCfg, PubIpService, clear_default, install_default};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // バックグラウンドで公開IPアドレスとシステムネットワークの変化を監視するサービスを起動
    let svc = PubIpService::start(PubIpCfg::default());
    install_default(svc.clone());
    // 最初の2重スタックSTUNおよびBT DHT検出が法定人数のコンセンサスに達するまで待機
    let snap = svc.wait_ready(Duration::from_secs(3)).await?;
    println!(
      "v4={:?} ({:?}) v6={:?} ({:?})",
      snap.v4, snap.nat_v4, snap.v6, snap.nat_v6
    );
    clear_default();
    OK
  })
}
```

### `PubIpService`

`hio`イベントループ内で動作する2重スタック検出とハートビートサービス：

- IPv4とIPv6はそれぞれ並行して検出を行い、片方のスタックが利用不可でも互いにブロックしません；
- EWMA RTTと指数関数的コールドダウンに基づくヘッジ型レースコントローラーで、プロバイダーごとにグループ化して投票（`ConsensusTally`）；
- `PlatformNetMonitor`（Linux `AF_NETLINK`、macOS `PF_ROUTE`、およびクロスプラットフォームのポーリングフォールバック）を統合し、ネットワークインターフェースやルーティングに変更があった後、デバウンスウィンドウを経て更新をトリガーします。

### `DhtProber`とミラーコールドスタート

[mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh)経由で、アリババやテンセント等のDoHサーバーにBitTorrentルートノードのAAAAレコードを優先的にクエリし、`"want": ["n4", "n6"]`を含むBEP 32/BEP 42リクエストを送信します。必要に応じて、清華大学TUNAや中国科学技術大学のミラーにあるUbuntu公式`.torrent`を取得し、IPv6 TrackerとBTの`PORT`メッセージを通じて、国内の低遅延DHTネットワークをコールドスタートします。

### スナップショット読み取りとコア間複製

`current`は、スレッドローカルかつゼロ割り当てで最新スナップショットの読み取りを提供します。

`replica_channel()`はSPSCチャネルを作成します；`add_replica_tx(tx)`は送信側をサービスに登録し、直ちに現在のスナップショットを1部プッシュします。`spawn_replica_listener(rx)`はワーカーコアでミラーリスナーを起動し、ミューテックスやアトミック変数に依存せずに公開エンドポイントを共有できます。

`trigger_refresh()`は、バックグラウンドに即時1回の検出実行を要求します。

## 機能スイッチ

デフォルトでは重い依存関係は有効になっておらず、`bbb`とコアの`msync`はTLSなしのサイズを維持します：

- `doh`：RFC 8484 DoH解析。[mpath-doh](https://atomgit.com/net3/mpath/tree/main/mpath-doh)と`hio`のTLS/リクエストスタックを導入します；
- `dht`：BitTorrent Mainline DHTのエンコード/デコード。`doh`と組み合わせることでオンライン検出が可能です；
- `mirror`：IPv6 DHTミラーコールドスタート。`doh`と`dht`を暗黙的に含みます；
- `netmon`：Linux `AF_NETLINK`/macOS `PF_ROUTE`によるネイティブなネットワークイベント監視。有効でない場合はポーリングにフォールバックします；
- `full`：上記のすべて。

STUNリフレクション、ローカルNICスキャン、コンセンサス投票、および設定タイプは常時利用可能です。
