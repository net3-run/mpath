# 終端狀態機、狀態同步與本地預測

`bbb-term` 是零運行時、無外部 I/O 的終端引擎，由 VT500/xterm/OSC 解析器、螢幕差異演算法、狀態同步協議（SSP）和自適應按鍵預測組成，使用 [autozstd](https://crates.io/crates/autozstd) 與 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 完成壓縮編碼。

伺服器端將終端輸出解析為網格狀態，只傳輸螢幕差分快照，用戶端在封包遺失、漫遊或高延遲網路中仍能收斂到一致畫面。

## 效能

${ ./bench/overview.md }

## 使用與介面

```rust
//! 演示 `SspHost`、分片同步到 `SspClient`、螢幕差分與本地輸入預測。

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

  // 用戶端排隊按鍵，並立即在本地畫面層做自適應預測回顯
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // 遠端 PTY 回顯字符，打包 SSP 壓縮狀態分片
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // 用戶端重組狀態分片，並收斂已確認的本地預測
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

  // 編碼增量狀態幀並在本地回放，再產生 ANSI 控制序列刷新終端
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

### 終端解析與螢幕網格

- `VtParser::feed`：掃描 ASCII 連續可列印段與 CSI / OSC / SGR / DECRQM / Kitty 鍵盤協議 / `DECSCUSR` 光標樣式序列並更新 `Screen`；處理 DEC 製表符字符集、`IRM` 插入模式、自定義製表位、捲動區內的 `CUU`/`CUD` 邊界夾緊，以及 `?5` 反顯、`?1007` 交替捲屏、`?1048` 光標儲存等模式。
- `Screen`：維護主備緩衝與捲動區域；每格 `Cell` 固定 8 位元組，顏色存入按屏共享的 `StyleTable`，200×60 螢幕約 96 KiB。
- 字素簇：組合音符、`U+200D` 零寬連接、`U+FE0F` 變體選擇符與地區旗幟在解析、差分量和 ANSI 渲染中保持完整，純文字行不分配額外記憶體。

### 狀態差異與終端序列渲染

- `encode_diff_to_vec` / `decode_apply_diff`：行級髒區與最小捲動提示的增量幀編解碼。
- `render_ansi`：直接寫入 `Vec<u8>`，僅輸出最小光標定位、顏色切換、局部擦除與重複字符 `REP` 序列；`DECSCNM` 反顯與 `?1007` 交替捲屏隨模式變化同步到外層終端。

### 狀態同步協議與輸入預測

- `SspHost` / `SspClient`：提供 8 ms 合併視窗、按線速退讓重傳的幀分片、確認收斂與終端大小同步；`DEC 2026` 同步輸出期間聚合整幀，遺失幀後優先從已確認快照重發。
- `PredictionEngine`：支援 `Adaptive`、`Always`、`Never`、`Experimental` 四種模式。行內插入與退格會把光標後的文字整體右移或左移，寬字符與字素簇所在行退化為覆蓋；新字符沿用左側儲存格樣式，伺服器端確認後再傳播真實樣式。錯配只作廢該預測世代及更晚世代，密碼欄等無回顯情境永不確認；確認前不關閉預測（遲滯），長時間未確認時用底線提示卡頓。`StatusBanner` 可渲染重連與弱網提示列。

## 效能評測明細

${ ./bench/detail.md }
