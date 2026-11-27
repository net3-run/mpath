# 终端状态机、状态同步与本地预测

`bbb-term` 是零运行时、无外部 I/O 的终端引擎，由 VT500/xterm/OSC 解析器、屏幕差异算法、状态同步协议（SSP）与自适应按键预测四部分组成，使用 [autozstd](https://crates.io/crates/autozstd) 与 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 完成压缩编码。

终端输出在服务端本地解析为网格状态，仅对屏幕差分快照执行增量传输，可在丢包、漫游或高延迟网络中保持客户端屏幕最终一致。

## 使用与接口

```rust
//! 演示 `SspHost`、分片同步至 `SspClient`、屏幕差分与本地输入预测。

use std::time::{Duration, Instant};

use bbb_term::{
  PredictMode, PredictionEngine, Screen, SspClient, SspHost, apply_diff, diff_screen, render_ansi,
};

fn main() -> aok::Result<()> {
  let start = Instant::now();
  let mut host = SspHost::new(80, 24);
  let mut client = SspClient::new(80, 24);
  let mut pred = PredictionEngine::new(PredictMode::Adaptive);
  pred.update_srtt(Duration::from_millis(60));

  // 客户端排队按键并立即在本地画面层做自适应预测回显
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // 远端 PTY 回显字符并打包 SSP 压缩状态分片
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // 客户端重组状态分片并收敛已确认的本地预测
  let mut latest_ack = 0;
  for pkt in frag_li {
    if let Some(upd) = client.on_wire_fragment(&pkt)? {
      latest_ack = upd.echo_ack;
    }
  }
  pred.cull(client.screen(), latest_ack, start + Duration::from_millis(30));

  // 生成增量 ANSI 控制序列用于刷新本地终端
  let diff = diff_screen(Some(&prev), client.screen());
  let mut synced = prev.clone();
  apply_diff(&mut synced, &diff)?;

  let mut ansi = Vec::new();
  render_ansi(Some(&prev), &synced, &mut ansi);
  assert!(!ansi.is_empty());
  Ok(())
}
```

### 终端解析与屏幕网格

- `VtParser::feed`：扫描 ASCII 连续可打印段与 CSI / OSC / SGR / DECRQM / Kitty 键盘协议 / `DECSCUSR` 光标样式序列并更新 `Screen`。
- `Screen`：维护主备缓冲区、滚动区域、24 位真彩色属性、光标样式与待回传终端标题 OSC 队列。

### 状态差异与终端序列渲染

- `diff_screen`：计算行级脏区与最小行滚动提示，生成紧凑 `FrameDiff`。
- `render_ansi`：直接写入 `Vec<u8>`，仅输出最小游标定位、颜色切换与局部擦除序列。

### 状态同步协议与输入预测

- `SspHost` / `SspClient`：提供带 `8 ms` 合并窗口与线速退让重传的帧分片、确认收敛及终端大小同步。
- `PredictionEngine`：支持 `Adaptive`、`Always`、`Never`、`Experimental` 四种模式，在 RTT 偏高或丢包时预测普通输入与退格，并在服务端确认后零闪烁消隐；`StatusBanner` 可渲染重连与弱网提示条。
