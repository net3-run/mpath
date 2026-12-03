# マルチパス・マルチキャリア伝送アーキテクチャ

`mpath` は高遅延・高パケットロス・低性能のクロスプラットフォームノード向け、独立したマルチパス伝送プロトコルスタックである。`hio` の完了型/レディ型統一非同期ドライバとゼロコピーバッファプールを採用し、コントロールプレーン確立、NAT 穴あけ、マルチキャリア送受信、フロー別輻輳制御をプラグイン可能な crate 族としてデカップリングする。

## モジュール境界と依存トポロジー

```mermaid
flowchart TD
  App["上位アプリケーションまたは仮想ネットワーク"] --> Boot["mpath-boot (デュアルスタック 4 チャネル穴あけ、STUN、TCP 同時オープンと再利用ブートストラップ)"]
  Msync["msync (マルチパス増分同期エンジンとコマンドライン)"] --> Boot
  Bbb["bbb (クロスプラットフォーム・マルチパス・弱網端末、ローカル予測と無意識レベルの再接続)"] --> Boot
  Bbb --> BbbTerm["bbb-term (純状態機械 VT パース、差分同期とローカル予測)"]
  Boot --> Hio["mpath-hio (hio ゼロコピーランタイム、UDP/TCP キャリアとアセンブリ層)"]
  Boot --> Obfs["mpath-obfs (ihash ベースのストリームスキャンと O(1) セッションデミュークス)"]
  Boot --> Punch["mpath-punch (デュアルスタック穴あけ戦略、DualStackProfile とコーディネーター)"]
  Boot --> PubIp["mpath-pubip (デュアルスタックパブリック IP 探査、BT IPv6 DHT とネットワークリスニング)"]
  Boot --> Ssh["mpath-ssh (ネイティブ hio SSHv2 コントロールチャネル)"]
  Msync --> Hio
  Msync --> Ssh
  Bbb --> Ssh
  PubIp --> Doh["mpath-doh (マルチソース DoH 解決とポイズニング対策フィルタ)"]
  PubIp --> Nat["mpath-nat (NatType / STUN / NAT-PMP / PCP)"]
  Hio --> Core["mpath-core (sans-I/O マルチパス状態機械)"]
  Hio --> Ctl["mpath-ctl (コントロールブートストラップと統一シグナリング)"]
  Hio --> Punch
  Hio --> Link["mpath-link (リンクアドレスと AsyncLink)"]

  Ssh --> Ctl
  Ssh --> Codec["mpath-codec"]
  Punch --> Ctl
  Punch --> Nat
  Punch --> Link

  Nat --> Link
  Core --> Link
  Core --> Cc["mpath-cc (Congestion と多戦略静的列挙)"]

  Sim["mpath-sim (publish=false 離散ネットワークシミュレーションと再利用リレー)"] --> Core
  Sim --> Punch
  Sim --> Nat
  Sim --> Link
  Sim --> Ctl
```

## コントロール層コーディネーションと穴あけフロー

`mpath-ctl` は `mpath-codec` と `thiserror` への依存のみで、NAT 分類・穴あけ戦略・データプレーンとはデカップリングしている。各種シグナリングは統一メッセージエンベロープ `ControlMsg { kind: u16, req_id: u32, payload: Vec<u8> }` によりルーティング空間を隔離する：

- `0x0000..=0x00FF`：セッション初期化とマルチパスメタ情報ネゴシエーション
- `0x0100..=0x01FF`：穴あけ能力プロファイル交換と双端の衝突回避コーディネーション
- `0x0200..=0x02FF`：Cone UDP マルチポート協調穴あけシグナリング
- `0x0300..=0x03FF`：対称 NAT ポート予測と周波数掃引穴あけシグナリング
- `0x0400..=0x04FF`：TCP 同時オープンコーディネーションシグナリング
- `0x8000..=0xFFFF`：上位業務カスタムコントロール拡張

```mermaid
sequenceDiagram
  participant A as ノード A (mpath-hio / シミュレーション)
  participant Ctl as ControlBootstrap / ControlChannel (mpath-ctl)
  participant B as ノード B

  A->>Ctl: コントロールチャネル確立 (SSH stdio / リレー / 直接接続)
  Ctl-->>B: 双方向信頼性のあるコントロールチャネル確立
  Note over A,B: フォールバックパス準備完了、RelayLink によるゼロウェイトセッション確立可能

  par 第一段：プロファイル交換とロール裁定 (0x0100)
    A->>B: PunchProfile (NatType, 候補アドレス, local_nonce)
    B->>A: PunchProfile (NatType, 候補アドレス, remote_nonce)
  end
  Note over A,B: 双方が同時穴あけ開始時は local_nonce > remote_nonce でステートレスに衝突回避スタックを打破

  alt 直接接続条件充足
    Note over A,B: 9x9 NAT マトリクスに基づき戦略を選択 (0x0200 Cone / 0x0300 Sym / 0x0400 Tcp)
    A->>B: PunchStrategy::initiate 協調タイマーシグナリング
    B-->>A: PunchStrategy::respond 応答しローカルソケットをバインド
    A<-->B: 同一ハンドル並行探査と PunchPacket 検証
    Note over A,B: ゼロ fd スイッチで Vec<PunchedPath> を mpath-core マルチパス集約に移管
  else 対称壁による遮断またはパスタイムアウトバックオフ
    Note over A,B: バックオフとブラックリスト保護に移行、RelayLink フォールバック経路を保持
  end
```

## 非同期とゼロコピー設計

- 完了型所有権伝達：`AsyncLink<B: OwnedBuf>` は `send_to(dst, buf)` と `recv_from(buf)` によりバッファ所有権を元経路で返却し、`SlabPage` と `LocalSlabPool` と組み合わせて定常時のゼロヒープ割り当てを実現。Linux では `UDP_SEGMENT` バッチ処理を自動有効化し、Windows と macOS でもシームレスに動作する。
- コントロールプレーンとデータプレーンのデカップリング：`ControlBootstrap` と `ControlChannel` は初期シグナリング確立とデカップリングメッセージ配信のみを担当し、SSH stdio・リレー・カスタムトランスポート・直接接続ブートストラップに対応。
- 対称型プラグイン可能穴あけ：`PunchStrategy<B, H>` はアクティブ側 `initiate` とパッシブ側 `respond` を統一的にカプセル化。Cone、Sym（EasyTier 84/25 ソケットアレイと全周期 LCG ポートスプラッシュを含む）、TCP 同時オープン戦略はすべて `mpath-punch` に統合。`DualStackProfile` はパブリック IPv4、パブリック IPv6、オーバーレイ/ローカル IPv4（Tailscale / LAN）、オーバーレイ IPv6 の 4 独立チャネルを同時並行競走し、最初のヒットでセッション確立、残りは `HioMpPathAdder` によるオンラインホット集約。パス MTU は IPv4 `1340->1472 B` と IPv6/オーバーレイ `1200->1452 B` の族別探査を採用し、`dont_frag_ok` 保護、`EMSGSIZE` ゼロ RTT 上限狭域化、混合ストリームブラックホール検出と連動してニーズベースの段階降格再探査を実施。
- 非同期ノンブロッキングマルチパスとフロー別輻輳スケジューリング：各ブロッキングパスは独立 TX タスクで非同期に排空し、スロースループのヘッドブロックを解消。`StreamClass` は高スループットおよびオンデマンドストリームに `Highspeed`（遅延勾配とランダムパケットロスのデカップリング、trTCM 帯域制限アダプティブアンロック再探査）を割り当て、バックグラウンド同期ストリームに `Smooth` を割り当て、ECF/BLEST 非対称 RTT スケジューリングと組み合わせパブリック網と低遅延トンネルの混走による再順序ブロックを回避。`RELIABLE_STREAM` を宣言した TCP サブパスはパケットレベル再送と二段階輻輳制御をスキップ。

## ネットワークシミュレーション選定と組み込みフレームワーク

Rust における一般的なネットワークシミュレーション方案の比較：

| 方案                     | 動作メカニズム                                                | 適用レイヤー                                      | `hio` および伝送状態機械との適合度                                                                                         |
| :----------------------- | :------------------------------------------------ | :---------------------------- | :--------------------------------------------------------------------------- |
| `bach`                   | 決定論的バーチャルクロックと組み合わせ可能キュー              | UDP / QUIC プロトコルスタック                     | 考え方が最も近いが、`AsyncLink<OwnedBuf>` とマルチパス NAT マトリクスへのネイティブ適応なし                                |
| `turmoil`                | `tokio::net` をインターセプトし遅延・パケットロスを注入       | Tokio 分散型サービス                              | `tokio` にバインドされ、sans-I/O や `hio` には非適用                                                                       |
| `madsim`                 | Tokio ランタイムを置き換えクロックと乱数源をハイジャック      | Tokio クラスタ決定論テスト                        | `tokio` に強くバインドし、重度のランタイム結合を招く                                                                       |
| `Linkem`                 | Linux `netns` とカーネル `netem` 仮想 NIC                     | Linux 実バイナリブラックボックス負荷テスト        | Linux root 権限に依存し、macOS でローカルミリセカンド級再現不可                                                            |
| [mpath-sim](./mpath-sim) | 決定論的離散イベントクロック、`LinkProfile` と 9 状態仮想 NAT | プロトコルカーネル、穴あけマシンと `hio` ドライブ | 外部ランタイム依存ゼロ、10 秒内で WAN パケットロス・ISP トークンバケット帯域制限・NAT 穴あけのミリセカンド級再現をサポート |

シミュレーションパッケージは `Cargo.toml` で `publish = false` を設定し、問題の再現と修復はまず [mpath-sim](./mpath-sim) でオフライン実行、その後マルチノードパブリック網実測を行う。

## モジュール一覧

ワークスペースには 17 個の高結合パッケージを含み、全量で `Arc` / `Mutex` / 原子変数ゼロ、`ihash` 全静的ゲート有効化：

### 基礎インターフェースとプロトコル層

- [mpath-codec](./mpath-codec)：バイナリエンコード/デコード器、`Reader`、`Writer`、`Encode`、`Decode` を定義。
- [mpath-link](./mpath-link)：ランタイム結合のないリンクアドレスと能力ビットモデル、ゼロコピー非同期 `AsyncLink<B: OwnedBuf>` を定義。
- [mpath-ctl](./mpath-ctl)：デカップリングされたコントロールプレーン確立とシグナリングチャネル抽象、`ControlBootstrap`、`ControlChannel`、`PeerEndpoint`、ドメイン別 `ControlMsg` を定義。
- [mpath-doh](./mpath-doh)：`hio` ベースのマルチソース RFC 8484 DoH リゾルバ、国内外ブートストラップ IP ホワイトリスト・ヘッジ競走・ポイズニングフィルタを内蔵。
- [mpath-nat](./mpath-nat)：9 状態 `NatType` モデル、RFC 5389 STUN エンコード/デコード、`NatClassifier`、NAT-PMP（RFC 6886）/ PCP（RFC 6887）ステートレスエンコード/デコード。
- [mpath-pubip](./mpath-pubip)：デュアルスタックパブリック IPv4 / IPv6 探査、オーバーレイネットワーク（Tailscale/WireGuard）アドレス別軌道抽出、BT IPv6 Mainline DHT（BEP 32 / BEP 42）と大学ミラーコールドスタート、クロスプラットフォーム切断イベントリスニング、クロスコア SPSC キャッシュ。
- [mpath-obfs](./mpath-obfs)：高速 `ihash` スキャンヘッダ（20 バイト）と単パスハードウェア `AES-128/256-GCM` / `AEGIS-128L` AEAD（32 バイト）をサポートし、`O(1)` セッションデミュークスと `2048` ビットスライディングウィンドウによるリプレイ防止を結合。

### 輻輳制御、カーネル、穴あけとランタイム層

- [mpath-cc](./mpath-cc)：多戦略静的列挙輻輳制御エンジン（`Congestion` が共有 `CoreState` を昇格、`Highspeed`、`Smooth`、`Balanced`、`Fixed` 戦略およびホットスイッチングを含む）。
- [mpath-core](./mpath-core)：純 sans-I/O マルチパス ARQ 状態機械、独立パケット番号空間、`FlightRing` 定長リング型インフライト追跡、スライディングビットマップ `RecvBitmap`、クロスパス 64-bit `SNACK`、`ACK_FREQUENCY` 周波数低減、`SkipSeq` 引退、`RELIABLE_STREAM` バイパス、マイクロ冗長テールパケットクローン、`on_datagram_bytes` ゼロコピー受信パスを提供。
- [mpath-punch](./mpath-punch)：デュアルスタック並行穴あけコーディネーションと多戦略実装、`DualStackProfile`、`PunchCoordinator`、Cone UDP（`0x0200`）、対称 NAT 予測周波数掃引（`0x0300`）、TCP 同時オープン（`0x0400`）戦略を内蔵。
- [mpath-hio](./mpath-hio)：`hio` ベースの単コアゼロコピー非同期ランタイムと伝送キャリア、`SlabPage`、`LocalSlabPool`、バッチ送受信と `UDP_SEGMENT` / `ECN_ECT0` オフロード、4 段ビットマップ `MuxTimerWheel`、`HioUdpLink`、`TcpLink` / `TcpListener`、`HioPunchHost`、`HioMpMux`、`HioMpPathAdder` ダイナミックホットパス追加、デッドパススロット回収、`MpShardHandle` を提供。
- [mpath-boot](./mpath-boot)：再利用可能なデュアルスタック 4 チャネル穴あけ、UDP 競走、TCP 同時オープン、ホット集約、ローミングブートストラップ層、`msync` や `bbb` 等の上位ツールからの直接接続を可能にする。
- [mpath-ssh](./mpath-ssh)：`hio` ネイティブ実装の非同期 SSHv2 コントロールプレーンチャネル、外部 `ssh` プロセス生成なしで標準ストリーム経由の `ControlMsg` 転送が可能。

### アプリケーション端末、同期エンジンとシミュレーションパッケージ

- [bbb-term](./bbb-term)：ランタイム依存のない端末状態機械（VT パーサー、Screen グリッド差分計算、ANSI 増分レンダリング、ローカル推測エコーエンジン）。
- [bbb](./bbb)：クロスプラットフォーム・マルチパス・弱網インタラクティブ端末とシングルラインコマンド実行ツール、`mpath-boot` 全チャネル穴あけ、`bbb-term` 予測エコー、シームレス自動再接続を統合。
- [msync](./msync)：FastCDC チャンク分割、範囲要約比較、ゼロ RTT 増分直接プッシュ、`Rc<[ChunkMeta]>` とコア別 SPSC `ComputePool`、アダプティブ `zstd` パススルー、SSH コントロールブートストラップ、OS ランダム/固定マルチポートプール、デカップリング UDP/TCP 並行のマルチパス高速増分同期エンジン。
- [mpath-sim](./mpath-sim)：決定論的離散イベントネットワークシミュレーション、ISP トークンバケット帯域制限、`ChannelData` 再利用リレー `RelayLink`、9 状態仮想 NAT、エンドツーエンド障害注入、NAT 穴あけテストパッケージ（`publish = false`）。
