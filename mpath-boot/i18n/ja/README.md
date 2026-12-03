# デュアルスタック・ホールパンチとマルチパス・ブートストラップ

`mpath-boot` は、マルチパスアプリケーションの接続確立フローを独立したブートストラップ層として切り出し、STUNリフレクション、パブリックネットワークとオーバーレイ／プライベートネットワークの4チャネル並行ホールパンチ、UDPレーシング、TCP同時オープン、およびネットワーク切断時のポート変更ローミングを提供し、[msync](https://atomgit.com/net3/mpath/tree/main/msync) と [bbb](https://atomgit.com/net3/mpath/tree/main/bbb) で共有される。

基盤には [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)、[mpath-pubip](https://atomgit.com/net3/mpath/tree/main/mpath-pubip)、[mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)、および [mpath-obfs](https://atomgit.com/net3/mpath/tree/main/mpath-obfs) を使用する。

クライアントは RFC 8305 に従って並行フォールバックを行う。UDPホールパンチの開始から 200 ms 後にすべてのTCP候補へ同時にダイヤルし、最初に成功した候補を採用するため、UDPがブロックされている場合でもホールパンチのウィンドウ全体を待ち続けることはない。候補プロファイルの構築ではまずローカルインターフェースをスキャンし、グローバルまたはULAのIPv6アドレスがない場合はv6 STUNをスキップする。

## 使用方法とインターフェース

```rust
//! 共有ポートビュー、デュアルスタック候補プロファイル、および平文／難読化キャリアの構築を示す。

use std::net::{IpAddr, Ipv4Addr};

use hio::Runtime;
use mpath_boot::{
  BootPortSpec, CLIENT_GLARE_NONCE, ObfsCarrier, PlainCarrier, SharedBootPool, extract_tcp_addr_li,
  extract_udp_addr_li,
};
use mpath_obfs::ObfsKey;

fn main() -> aok::Result<()> {
  let rt = Runtime::new()?;
  rt.block_on(async {
    // 共用の4レーンUDPポートとTCPリスニングポートを集約する
    let spec = BootPortSpec {
      udp_v4_port_li: vec![45_001, 45_002],
      udp_v6_port_li: vec![45_003],
      priv_v4_port_li: vec![45_004],
      priv_v6_port_li: vec![],
      tcp_v4_port: 46_000,
      tcp_v6_port: 46_001,
    };
    let pool = SharedBootPool::from_parts(spec, Default::default(), Default::default());

    // ピアから見えるIPアドレスに基づいてホールパンチ候補プロファイルを構築し、UDP/TCPアドレスリストを抽出する
    let loopback = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let profile = pool.build_profile(CLIENT_GLARE_NONCE, Some(loopback));
    let udp_li = extract_udp_addr_li(&profile);
    let tcp_li = extract_tcp_addr_li(&profile, Some(loopback), 46_000, 46_001);

    assert_eq!(udp_li.len(), 2);
    assert_eq!(tcp_li.len(), 1);

    // 後続の接続確立で選択する、ゼロコンフィグの平文または難読化キャリア
    let _plain = PlainCarrier;
    let _obfs = ObfsCarrier::client(ObfsKey::from_uuid([0x11; 16]));
    Ok::<_, aok::Error>(())
  })?;
  Ok(())
}
```

### トランスポートキャリア

- `PlainCarrier`：`HioLink` の平文UDP/TCPトランスポートを直接使用する。
- `ObfsCarrier`：各UDP/TCPサブパスに `ObfsLink` を適用し、共有ポートのデマルチプレクシングに対応する。
- `AeadCarrier`：方向別のAES-256-GCMキャリア。2組のキースケジュールは1回だけ展開され、`Rc` によってすべてのホールパンチ用ソケットで共有される。

### ポートプールと候補プロファイル

- `bind_multi_lane_udp_pool` / `prepare_dual_stack_punch`：パブリックネットワークとオーバーレイネットワークのv4/v6並行チャネルをバインドし、STUNリフレクションを完了する。
- `SharedBootPool`：デーモンのSTUNマッピング、ローカルNICビュー、およびリスニングポートをキャッシュする；`fetch_refresh` / `apply_refresh` により、ロックフリーのバックグラウンド差分更新をサポートする。
- ゲートウェイポートマッピング：起動直後にデフォルトゲートウェイを検出し、RFC 6886 NAT-PMP / RFC 6887 PCP に従ってUDP/TCPリースを要求する。バックグラウンドでリース期間に応じて更新し、破棄時に解放する。各リクエストには短いタイムアウトを設け、ゲートウェイがない場合やCI環境でもブートストラップをブロックしない。

### 接続確立、多重化、ローミング

- `boot_client_p2p` / `boot_server_p2p`：シングルセッションのピアツーピア・デュアルスタック接続確立と、バックグラウンドホールパンチによるパスのホット収束。
- `boot_mux_client` / `mux_daemon_spray`：共有デーモンポート上でのマルチセッションの難読化接続確立、シンメトリックNAT向けの協調スプレー、およびTCP同時オープン（`obfs_tcp_sim_open`）。
- `roam_obfs_udp`：ネットワーク切り替え後に新しいUDPポートでプローブを行い、既存のマルチパスセッションを移行する。
