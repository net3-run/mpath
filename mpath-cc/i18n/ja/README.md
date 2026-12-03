# 多パス混雑制御

各論理パスに対して I/O なし・アロケーションなし・trait オブジェクトなしの混雑制御を提供する。入力として ACK・ロス・タイムアウトのサンプルを受け取り、出力としてウィンドウ・pacing・送信決定を生成する。時刻は呼び出し側から `Instant` で渡し、コントローラはタイマーを起動しない。

同一コネククションの複数パスはそれぞれ独立したインスタンスを持つ。4 種のアルゴリズムは `match` による静的ディスパッチで分岐し、実行中にもインプレースで切り替えでき、ウィンドウ・RTT・インフライトバイト・pacing 状態を継承する。

## 性能比較

${ ./bench/overview.md }

## 使用法とインターフェース

```rust
//! ACK・ロスサンプルの送付、送信決定の消費、混雑制御モードのインプレース切り替えをデモする。

use std::time::{Duration, Instant};

use mpath_cc::{AckSample, Congestion, CongestionConfig, CongestionMode, LossSample};

fn main() {
  let cfg = CongestionConfig::default();
  let now = Instant::now();
  let mut cc = Congestion::new(CongestionMode::Highspeed, cfg, now);

  // 传输レイヤーが 1 回のパス ACK サンプルを報告
  cc.on_ack(AckSample {
    now,
    pkt_num: 1,
    acked_byte: 1_200,
    rtt: Duration::from_millis(20),
    ack_delay: Duration::ZERO,
    delivered: 1_200,
    delivered_time: now,
  });

  // スケジューラが現在送信可能か、および 1 バッチあたりのバースト上限を照会
  let decision = cc.decision(now + Duration::from_millis(20));
  if decision.can_send {
    cc.on_sent(u64::from(decision.burst_byte_max));
  }

  // 実行中にインプレースでモードを切り替え、ウィンドウ・RTT・インフライトバイト・pacing 状態を保持
  let balanced = cc.switch_mode(CongestionMode::Balanced, now + Duration::from_millis(40));
  assert_eq!(balanced.to, CongestionMode::Balanced);

  // ロスイベント発生で Balanced のウィンドウが後退
  cc.on_loss(LossSample {
    now: now + Duration::from_millis(60),
    pkt_num: 2,
    lost_byte: 1_200,
    persistent: false,
  });

  // 再切り替え時は縮小後のウィンドウを継承し、スロースタートをやり直さない
  let smooth = cc.switch_mode(CongestionMode::Smooth, now + Duration::from_millis(80));
  assert_eq!(smooth.to, CongestionMode::Smooth);
  assert_eq!(cc.snapshot().cwnd, smooth.cwnd);
}
```

### 構築と切り替え

`Congestion::new(mode, cfg, now)` で指定モードのコントローラを生成、`with_default(cfg, now)` は `Highspeed` を使用、`new_with_tuning` は高速エンジンパラメータを別途指定、`from_core` は既存の `CoreState` から復元する。

`switch_mode(mode, now)` がインプレースでアルゴリズムを差し替え、旧モード・新モード・継承された `cwnd`・`ssthresh`・`srtt`・`min_rtt`・`inflight`・`pacing_rate` を含む `SwitchEvent` を返す。

`mode`・`cfg`・`tuning` / `set_tuning`・`core_ref` / `into_core` は内部状態の照会または移行に使用。

### イベント入力

`AckSample` のフィールドは `now`・`pkt_num`・`acked_byte`・`rtt`・`ack_delay`・`delivered`・`delivered_time` を含む。`ack_delay` はキュー遅延から控除される。`on_ack` が単一 ACK を送付、`on_ack_with` / `on_ack_rate` は付加的なレートサンプルを伴って送付可能。

`LossSample` の `persistent` は回復ラウンドが未解決であることを示す。`on_loss` がロスを送付、`on_loss_detail(sample, repeat_loss)` は `repeat_loss` で再送信パケットの再ロスをマーク（LADR）。回復クールダウン中の重複ロスはウィンドウの重複減算を行わない。

`on_timeout(now)` がインフライトバイトをクリアし、ウィンドウを下限まで下げたうえで再探索を行う。`on_ecn_ce(now)` / `on_ecn_ce_cnt(now, cnt)` は ECN 混雑マークを処理、`refund_spurious_loss(byte)` は誤検出ロスを返却する。

### 送信登録と照会

`on_sent(byte)` が NIC に引き渡したバイト数を登録、`on_sent_at(byte, now)` は送信時刻も記録して pacing 計算に供する。`on_overhead_at` はヘッダを含むオーバーヘッド込みの送信量を登録する。

`decision(now)` は `SendDecision` を返す：

- `can_send`：インフライトバイトがウィンドウ未満かどうか。
- `pacing_delay`：次の pacing 時間窓が開放するまで待つ時間。
- `cwnd`・`inflight`：現在のウィンドウとインフライトバイト。
- `burst_byte_max`：1 回のバースト上限。`min(設定上限, cwnd)` を採用、`Smooth` ではさらに 8 KiB に厳格化。呼び出し側では引き続きパス MTU と送信キュー残量とで最小値を取る必要がある。

`pto()` はリトライタイムアウトの推定値を返し、サンプルがない場合は 1 秒。`pacing_wait_for(byte, now)` は指定バイト数を送信するために必要な待機時間を返す。

`snapshot()` は `CongestionSnapshot` を返し、`mode`・`cwnd`・`ssthresh`・`srtt`・`min_rtt`・`inflight`・`pacing_rate`・`queue_delay`・`loss_ppm`・`state` を含む。`cwnd`・`ssthresh`・`srtt`・`min_rtt`・`inflight`・`pacing_rate`・`state`・`loss_ppm` にはクイックアクセスを提供。

### モード

| モード      | 概要                                                                                                | 用途                         |
| ----------- | ------------------------------------------------------------- | -------------------- |
| `Highspeed` | 到達帯域と最小 RTT を推定し、ProbeBw でローテーションしつつ ProbeRtt によるウィンドウ縮小探索を行う | 大容量ファイル・バックアップ |
| `Smooth`    | キュー遅延を目標値に収束させ、定期的にベースライン RTT を更新                                       | 背景更新・動画・ゲーム       |
| `Balanced`  | スロースタート、三次関数増加、RFC 9438 ロス後退（beta = 0.7）と回復クールダウン                     | デフォルト・汎用             |
| `Fixed`     | 固定ウィンドウと固定 pacing レート                                                                  | 制約リンク・決定論的テスト   |

`Highspeed` は到達帯域・キュー遅延勾配・ロス傾きを総合して pacing を調整する。キュー遅延が 10 ms 未満で上昇していない場合はランダムロスとして処理：ウィンドウは動かさず、pacing を `帯域 / (1 - ロス率)` に補正（上限 +25%）、実際のロスはセレクティブリトライで補う。ISP のトークンバケットによるクリップを検出したら実測レートをロックし、レート制限が解除されたら `2x → 4x → 8x` の階梯で探索を行う。

`Smooth` のキュー遅延は `rtt - min_rtt - ack_delay` で算出、基準超過なくロスも悪化していない場合はハーフをスキップ。ベースライン RTT は 60 秒ウィンドウ後に更新。バースト上限は固定 8 KiB。

`Fixed` は ACK とロスによるウィンドウ影響を無視し、統計の更新のみを行う。新規インスタンスは設定の固定レートを使用し、実行中に切り込んだ場合は現在の pacing レートを維持する。

### 設定

| フィールド           | デフォルト    | 意味                      |
| -------------------- | ----------- | ----------------------------- |
| `initial_cwnd`       | 12 000 バイト | 初期ウィンドウ            |
| `min_cwnd`           | 2 400 バイト  | ウィンドウ下限            |
| `max_cwnd`           | 64 MiB        | ウィンドウ上限            |
| `pacing_gain_ppm`    | 1 000 000     | pacing ゲイン（百万分率） |
| `burst_byte_max`     | 64 KiB        | 1 回あたりのバースト上限  |
| `target_queue_delay` | 10 ms         | `Smooth` の目標キュー遅延 |

`Fixed` モードでは `pacing_gain_ppm` が固定 pacing レートを表し、単位はバイト/秒（ゲインではない）。`sanitized()` はウィンドウと目標遅延を妥当な範囲にクランプする。

### 符号化・復号と数値ユーティリティ

`CongestionConfig`・`CongestionMode`・`CongestionState`・`CongestionSnapshot` は [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) の `Encode` と `Decode` を実装する。`Duration` はマイクロ秒 `u64` に符号化、モードと状態は `u8` に符号化。未定義の列挙値はエラーを返す。`SendDecision` と `HighspeedTuning` はローカルのみで使用され、ワイヤフォーマットには含まれない。

`num` モジュールは `mul_div`、`mul_div_ppm`、`mul_div_ns`、`byte_per_sec` を提供し、64 ビット固定小数点演算によってソフトウェアによる 128 ビット除算を回避する；`time` モジュールは `micro` を提供する；`MinMax` は O(1) のスライディングウィンドウ極値フィルタである。配送帯域を自身で見積もる必要がある場合は、`DeliveryRateEstimator` と `RateSample`、`PktRateState` を直接使用できる。

## 性能評価の詳細

${ ./bench/detail.md }
