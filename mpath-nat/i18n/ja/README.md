# NAT 動作の分類と STUN のエンコード/デコード

`mpath-nat` は I/O を行わない NAT 判定ライブラリです。STUN 探査で得られたマッピングアドレスを 9 種類の NAT 動作に分類し、ポートオフセットに基づいて対称 NAT の予測可能性や直接ホールパンッキング可否を判定します。

同じ crate には、RFC 5389 の STUN バインドメッセージのエンコード/デコード、NAT-PMP と PCP のポートマッピングメッセージの解析、および並列探査で再利用可能な EWMA とヘッジ遅延の計算機能も含まれています。

## 使用方法とインターフェース

```rust
//! STUN バインドメッセージのエンコード/デコードと NAT 動作の分類のデモ。

use std::{error::Error, net::SocketAddr};

use mpath_nat::{NatClassifier, NatProbeInput, NatType, StunReq, StunResp};

fn main() -> Result<(), Box<dyn Error>> {
  let tx_id = [7u8; 12];
  let req = StunReq {
    tx_id,
    change_ip: true,
    change_port: false,
    add_fingerprint: true,
  };

  // リクエストをエンコードして読み返し、FINGERPRINT と各フィールドの一致を検証
  let mut raw = [0u8; 128];
  let len = req.encode_to(&mut raw)?;
  let back = StunReq::decode_from(&raw[..len])?;
  assert_eq!(back, req);

  // マッピングアドレスを含むレスポンスを構築してデコード
  let mapped: SocketAddr = "203.0.113.10:41000".parse()?;
  let resp = StunResp {
    tx_id,
    mapped: Some(mapped),
    other: None,
    add_fingerprint: true,
  };
  let rlen = resp.encode_to(&mut raw)?;
  let got = StunResp::decode_from(&raw[..rlen])?;
  assert_eq!(got.mapped, Some(mapped));

  // 観測結果から NAT 動作を判定：マッピングが不変で、IP/ポート変更のレスポンスを受信していない場合
  let report = NatClassifier::classify(&NatProbeInput {
    local_addr: Some("192.168.1.2:5000".parse()?),
    mapped_primary: Some(mapped),
    mapped_other: Some(mapped),
    ..Default::default()
  });
  println!("{:?} stride={}", report.nat, report.stride);
  assert_eq!(report.nat, NatType::PortRestricted);
  Ok(())
}
```

完全なコードは [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-nat/examples/basic.rs) を参照。

### `NatType`

RFC 5780 と予測可能なステップ長の対称 NAT に合わせた 9 値の列挙型：

- `OpenInternet`：ローカルパブリックアドレスとマッピングアドレスが一致。
- `NoPat`：パブリック IP だが、ポートが 1:1 で書き換えられる。
- `FullCone`、`Restricted`、`PortRestricted`：エンドポイント非依存のマッピングを行うコーン型 NAT。違いは受信フィルタリング条件。
- `Symmetric`：マッピングポートが宛先アドレスによって変化し、オフセットは予測不能。
- `SymUdpFirewall`：既に出站レコードがある宛先からのパケットのみ許可。マッピング自体は宛先によって変化しない。
- `SymmetricEasyInc`、`SymmetricEasyDec`：ポートが固定の正/負のステップで増加/減少し、予測可能。ポートスプレーに利用可能。

判定補助：`is_open`、`is_cone`、`is_easy_sym`、`is_symmetric`。シリアライズは `as_u8` / `from_u8` を使用し、`Encode` / `Decode` を実装。

### `NatClassifier`

`NatProbeInput` は、1 回の探査で得られるすべての生観測データを受け取ります：

- `local_addr`：ローカルバインドアドレス。
- `mapped_primary`：メイン STUN エンドポイントが報告した外部アドレス。
- `mapped_other`：同じローカルソケットから 2 番目の STUN エンドポイントを要求して得られたマッピング。
- `mapped_stun_li`：クエリ順に記録された複数の独立 STUN マッピング。
- `recv_change_ip_port`、`recv_change_port`：RFC 5780 の IP 変更/ポート変更レスポンスが到達したか。
- `port_sample_li`：複数回の連続バインドで得られたマッピングポート。ステップ長の推定に使用。

`NatClassifier::classify(&input)` は `NatReport { nat, mapped, stride }` を返す。`stride` は推定されたポートステップ長で、推定できない場合は 0。

### STUN メッセージ

`StunReq` は Binding Request を表し、フィールドは 12 バイトの `tx_id`、`change_ip`、`change_port`、`add_fingerprint`。`encode_to(&mut buf)` でメッセージを書き込み長さを返し、`decode_from(pkt)` で magic cookie と FINGERPRINT を検証。`StunResp` は `mapped` と `other` の 2 つのオプションエンドポイントを持ち、エンコード/デコードのインターフェースは同じ。

### ポートマッピング

- `MapRequest` + `MapProtocol`：`encode_natpmp` で NAT-PMP リクエストを生成、`encode_pcp` で PCP リクエストを生成。
- `decode_natpmp_map` / `decode_pcp_map`：レスポンスを解析し、`MapLease` または `PcpMapResponse` を取得。
- `renew_after_sec`：リース期間に基づき更新時期を算出。

### 遅延推定

`EwmaRtt` は `record_ok(rtt_us)` で成功サンプルを平滑化（alpha は 1/4）、`record_fail(now_ns)` で指数バックオフによるクールダウンに入り、`in_cooldown` で現在クールダウン中かを照会。

`adaptive_hedge_delay(rtt_li, fallback, min_ms, max_ms)` は RTT の p75 に 1.5 を乗じ、指定区間内にクリップして並列リクエストのヘッジ遅延として使用。サンプルがない場合は `fallback` を返す。

### 関連 crate

- [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec)：バイナリの読み書きと `Encode` / `Decode`。
- [mpath-punch](https://atomgit.com/net3/mpath/tree/main/mpath-punch)：分類結果に基づいてホールパンッキング戦略を選択。
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：9 状態の NAT ゲートウェイをシミュレート。
