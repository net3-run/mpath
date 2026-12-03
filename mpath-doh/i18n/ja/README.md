# マルチソース DoH 再帰名前解決

`mpath-doh` は、[hio](https://atomgit.com/net3/hio) のシングルコア完了型非同期ランタイムを用いて実装された RFC 8484 DoH リゾルバ。起動時から中国国内（アリババ、テンセント、360）と海外（Cloudflare、Google、Quad9）の暗号化ノードのブートストラップ IP を内蔵しており、平文 DNS を使用せずに並列レースで名前解決を実行できる。

内部では適応型ヘッジングスケジューリング、TTL バウンドキャッシュ、ポイズニングフィルタリングにより可用性と低レイテンシを確保し、全経路で `Arc`、ロック、アトミック操作を使用しない。

## 使用方法とインターフェース

```rust
use aok::{OK, Void};
use hio::Runtime;
use mpath_doh::{DohCfg, DohResolver};

fn main() -> Void {
  Runtime::new()?.block_on(async {
    // 中国国内と海外の DoH ノードの静的 IP を内蔵したマルチソースレース型リゾルバを構築
    let resolver = DohResolver::new(DohCfg::default());
    // AAAA レコードと A レコードを並列解決し、ポイズニング応答または非パブリックアドレスを自動的にフィルタリング
    let (v6_li, v4_li) = resolver.resolve_dual("dht.transmissionbt.com").await;
    println!("IPv6={v6_li:?} IPv4={v4_li:?}");
    OK
  })
}
```

### リゾルバの構築

`DohResolver::new` は `DohCfg` に基づいてスレッドローカルなリゾルバを作成する。アップストリームごとに独立したブートストラップ IP ホワイトリストを関連付け、デフォルトでは中国国内ノードを優先し、複数キャリアのグループに分けて分散配置する。

### 名前解決メソッド

`resolve_a`、`resolve_aaaa`、`resolve_txt`、`resolve_dual` はいずれも並列ヘッジング方式でレースを行う。`NxDomain` が返された場合は、権威サーバーからの否定応答のセマンティクスを保持する。`resolve_dual` は AAAA と A のクエリを同時に送信し、デュアルスタックでの初回パケットによる接続確立の遅延を低減する。

### 応答フィルタリング

`is_sane_dns_ip` は応答アドレスがグローバルにルーティング可能なパブリックアドレス範囲に属するかを検証し、プライベートネットワーク範囲、CGNAT（`100.64.0.0/10`）、Fake-IP、Teredo、および一般的な DNS ポイズニングで使われるブラックホール IP を遮断する。
