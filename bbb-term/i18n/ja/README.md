# 端末ステートマシン、状態同期とローカル予測

`bbb-term` はゼロランタイム・外部 I/O 不要の端末エンジンで、VT500/xterm/OSC パーサー、画面差分アルゴリズム、状態同期プロトコル（SSP）、適応型キー入力予測で構成され、[autozstd](https://crates.io/crates/autozstd) と [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) により圧縮エンコーディングを実現する。

サーバー側は端末出力をグリッド状態にパースし、画面差分スナップショットのみを転送する。クライアントはパケットロス、ローミング、高レイテンシネットワーク下でも一致した画面に収束できる。

## パフォーマンス

${ ./bench/overview.md }

## 使い方と API

```rust
//! `SspHost`、`SspClient` へのスライス同期、画面差分、ローカル入力予測のデモ。

use std::time::{Duration, Instant};

use bbb_term::{
  PredictMode, PredictionEngine, Screen, SspClient, SspHost, decode_apply_diff, encode_diff_to_vec,
  render_ansi,
};
use mpath_codec::Reader;

fn main() -> aok::Result<()> {
  let start = Instant::now();
  let mut host = SspHost::new(80, 24);
  let mut client = SspClient::new(80, 24);
  let mut pred = PredictionEngine::new(PredictMode::Adaptive);
  pred.update_srtt(Duration::from_millis(60));

  // クライアントはキー入力をキューイングし、ローカル画面レイヤーで即座に適応型予測エコーを行う
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // リモート PTY が文字をエコーし、SSP 圧縮状態スライスをパッケージする
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // クライアントは状態スライスを再構築し、確認済みのローカル予測を収束させる
  let mut latest_ack = 0;
  for pkt in frag_li {
    if let Some(upd) = client.on_wire_fragment(&pkt)? {
      latest_ack = upd.echo_ack;
    }
  }
  pred.cull(
    client.screen(),
    latest_ack,
    start + Duration::from_millis(30),
  );

  // 増分状態フレームをエンコードしてローカルでリプレイし、ANSI 制御シーケンスを生成して端末をリフレッシュする
  let mut wire = Vec::new();
  encode_diff_to_vec(Some(&prev), client.screen(), &mut wire)?;
  let mut synced = prev.clone();
  decode_apply_diff(&mut synced, &mut Reader::new(&wire))?;

  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &synced, &mut ansi);
  assert!(!ansi.is_empty());
  Ok(())
}
```

### 端末パースと画面グリッド

- `VtParser::feed`：ASCII 連続印刷可能セグメントと CSI / OSC / SGR / DECRQM / Kitty キーボードプロトコル / `DECSCUSR` カーソルスタイルシーケンスをスキャンし `Screen` を更新。DEC タブ文字セット、`IRM` 挿入モード、カスタムタブストップ、スクロールエリア内の `CUU`/`CUD` バウンダリクランプ、`?5` 逆表示、`?1007` 別スクリーン、`?1048` カーソル保存などのモードを処理する。
- `Screen`：プライマリ・セカンダリバッファとスクロールエリアを管理。1 セルの `Cell` は固定 8 バイト、カラーは画面単位で共有する `StyleTable` に格納し、200×60 画面で約 96 KiB。
- グラフem クラスタ：合成ダイアクリティカル、`U+200D` ゼロ幅結合、`U+FE0F` バリアントセレクタ、リージョンフラッグはパース・差分・ANSI レンダリングで完全性を維持し、プレーンテキスト行は追加メモリを割り当てない。

### 状態差分と端末シーケンスレンダリング

- `encode_diff_to_vec` / `decode_apply_diff`：行レベルのダーティ領域と最小スクロール通知の増分フレームのエンコード/デコード。
- `render_ansi`：`Vec<u8>` に直接書き込み、最小限のカーソル移動、カラー切替、部分消去、文字繰り返し `REP` シーケンスのみを出力。`DECSCNM` 逆表示と `?1007` 別スクリーンはモード変化に伴い外側端末へ同期される。

### 状態同期プロトコルと入力予測

- `SspHost` / `SspClient`：8 ms 合併ウィンドウ、線速度に応じたバックオフ再送のフレームスライス、ACK 収束、端末サイズ同期を提供。`DEC 2026` 同期出力中はフルフレームをアグリゲートし、フレーム喪失時は確認済みスナップショットからの再送を優先する。
- `PredictionEngine`：`Adaptive`、`Always`、`Never`、`Experimental` の 4 モードをサポート。行内挿入とバックスペースはカーソル以降のテキストを全体として右シフトまたは左シフトし、全角文字やグラフem クラスタを含む行はオーバーライトにフォールバックする。新文字は左セルのスタイルを継承し、サーバー確認後に実際のスタイルを伝播。ミスは当該予測世代以降の世代のみを無効化し、パスワード欄などエコーなしの場面では決して確認されない。確認前に予測を無効化しない（ヒステリシス）ことで、長時間未確認時はアンダーラインで遅延を視覚化する。`StatusBanner` は再接続・低帯域通知バーをレンダリング可能。

## パフォーマンス評価詳細

${ ./bench/detail.md }
