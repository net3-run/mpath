# ランタイム非依存な NAT ホールパンチング協調

`mpath-punch` は NAT 越しに 2 経路を確立する役割を担う。双方の NAT 型と候補アドレスを交換し、直結・コーン・シンメトリック・リレーのいずれかの戦略を選択し、探知に成功したらセッションへ直接渡せるリンクを引き継ぐ。UDP が使用できない場合は TCP 同時オープンに切り替えることも可能である。

crate 自体は socket や時計に直接触れず、I/O はすべて `PunchHost` 経由、シグナリングはすべて `PunchSignal` 経由で注入される。そのため同一の戦略セットは実在の `hio` ランタイム上の [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio) で動作するほか、決定論的シミュレータ [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim) 上でも動作する。

## 使用法とインターフェース

```rust
//! 双方の NAT 型に基づいてホールパンチング戦略を選択し、ホールパンチング探知メッセージを検証するデモ。

use std::error::Error;

use mpath_nat::NatType;
use mpath_punch::{PUNCH_PKT_LEN, PunchMethod, PunchPacket, select_punch_method};

fn main() -> Result<(), Box<dyn Error>> {
  // コーン NAT に対して予測可能なシンメトリック NAT の場合、シンメトリック側のポート予測を使用
  let method = select_punch_method(NatType::FullCone, NatType::SymmetricEasyInc);
  assert_eq!(method, PunchMethod::SymToCone);

  // 探知パケットは固定 32 バイト、magic と CRC32 検証付き
  let ping = PunchPacket::ping(0xAABB, 7, 1);
  let mut raw = [0u8; PUNCH_PKT_LEN];
  let len = ping.encode_to(&mut raw)?;
  let back = PunchPacket::decode_verify(&raw[..len])?;
  assert_eq!(back.session_token, 0xAABB);

  // 相手側は自身の nonce で Pong を返す
  let pong = back.pong(9);
  assert_eq!(pong.sender_nonce, 9);
  println!("{:?} -> {:?}", back.kind, pong.kind);
  Ok(())
}
```

完全なコードは [examples/basic.rs](https://atomgit.com/net3/mpath/tree/main/mpath-punch/examples/basic.rs) を参照。

### 戦略選択

`select_punch_method(local, remote)` は双方の `NatType` を `UdpNatClass`（`Open`、`Cone`、`EasySym`、`HardSym`、`Unknown`）にマッピングし、決定テーブルを参照して `PunchMethod` を得る：

- `Direct`：双方がパブリックネットワーク上にある場合、直接接続。
- `Cone`：片側がオープン、または双方がコーン。
- `SymToCone`：コーンとシンメトリックの組み合わせ。
- `BothEasySym`：双方が予測可能なステップ長のシンメトリック NAT。
- `TcpSimOpen`：呼び出し側が UDP 経路が使用できない場合に `TcpPuncher` を別途選択する。決定テーブルからは返されない。
- `RelayOnly`：片側が不明またはハードシンメトリックの場合、リレーのみ。

### `PunchProfile` と候補アドレス

`PunchProfile` は `nat`、予測ステップ長 `stride`、衝突裁定用の `nonce`、および最大 `MAX_CANDIDATE_CNT` 個の `Candidate` を持つ。`Candidate` は `LinkAddr`、優先度、反射アドレスかどうかで構成される。`Encode` / `Decode` を実装しており、制御メッセージのペイロードに直接格納可能である。

### `PunchPacket`

固定 32 バイトの探知パケット。magic とバージョンの後に `kind`（`Ping` / `Pong`）、`flag`、`session_token`、`sender_nonce`、`seq` が続き、末尾 4 バイトが CRC32。

- `ping(session_token, sender_nonce, seq)` で探知を生成。
- `pong(local_nonce)` で応答を生成。
- `encode_to(buf)` で書き込み、長さを返す。
- `decode_verify(pkt)` で長さ、magic、バージョン、CRC32 を検証。

### `PunchCoordinator`

ホールパンチング一回の全体フロー：

- `negotiate(signal, local, req_id)` で `PunchProfile` を交換し、`nonce` の大小で `GlareRole` を決定し、リモートの profile、選択された戦略、ロールを返す。
- `run_strategy(peer_key, role, ctx, strategy)` はバックオフ、ブラックリスト、シンメトリックホールパンチングのミュテックスの下で戦略を実行し、`Vec<PunchedPath>` を返す。

`resolve_glare` は決定論的な同時開始裁定。`PunchBackoff` は失敗回数に応じて指数バックオフし、`PunchBlacklist` は連続失敗後に相手を一時的にブロックし、`SymPunchLock` は同一時刻に重量級シンメトリックホールパンチングが最大 1 つのみ実行されることを保証する。

### 組み込み戦略

- `ConePuncher`：候補アドレス交換後に双方向で探知を送り、コーン NAT に適用。
- `SymPuncher`：`sym_to_cone()` はコーン対シンメトリック向け、`both_easy_sym()` は双方が予測可能なシンメトリック向け。内部で `PortSpray` を用いて予測ポートの周辺にスプレーする。
- `TcpPuncher`：同一ローカルポートを再利用して TCP 同時オープンを行い、接続を検証する。

いずれも `PunchStrategy` を実装し、`method`、`signal_range`、`initiate`、`respond` を提供し、`PunchCoordinator` により呼び出される。

### `PunchHost` と `PunchSignal`

`PunchHost` は I/O と時計を抽象化する：バッファの確保/解放、UDP バインド、ポートプールへのバインド、TCP 同時オープン、スリープ、現在時刻、反射アドレスと TTL の設定。実装は `mpath-hio` の `HioPunchHost` と `ObfsPunchHost`、シミュレーション実装は `SimPunchHost` を参照。

`PunchSignal` は `ControlMsg` の送受信のみを要求する。`CtlPunchSignal` は任意の `mpath_ctl::ControlChannel` をシグナリングチャネルにアダプトできる。

### 関連 crate

- [mpath-nat](https://atomgit.com/net3/mpath/tree/main/mpath-nat)：NAT 型とステップ長。
- [mpath-ctl](https://atomgit.com/net3/mpath/tree/main/mpath-ctl)：制御メッセージとシグナリングチャネル。
- [mpath-link](https://atomgit.com/net3/mpath/tree/main/mpath-link)：リンクとアドレスの抽象化。
- [mpath-hio](https://atomgit.com/net3/mpath/tree/main/mpath-hio)：実 socket ホスト。
- [mpath-sim](https://atomgit.com/net3/mpath/tree/main/mpath-sim)：決定論的ホストと NAT 模擬。
