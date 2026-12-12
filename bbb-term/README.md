[![license](https://img.shields.io/badge/license-MulanPSL--2.0-blue.svg)](https://license.coscl.org.cn/MulanPSL2)

# 终端状态机、状态同步与本地预测

`bbb-term` 是零运行时、无外部 I/O 的终端引擎，由 VT500/xterm/OSC 解析器、屏幕差异算法、状态同步协议（SSP）和自适应按键预测组成，使用 [autozstd](https://crates.io/crates/autozstd) 与 [mpath-codec](https://atomgit.com/net3/mpath/tree/main/mpath-codec) 完成压缩编码。

服务端把终端输出解析为网格状态，只传输屏幕差分快照，客户端在丢包、漫游或高延迟网络中仍能收敛到一致画面。

- [性能](#性能)
- [使用与接口](#使用与接口)
  - [终端解析与屏幕网格](#终端解析与屏幕网格)
  - [状态差异与终端序列渲染](#状态差异与终端序列渲染)
  - [状态同步协议与输入预测](#状态同步协议与输入预测)
- [性能评测明细](#性能评测明细)
  - [VT 解析](#vt-解析)
  - [差异与渲染](#差异与渲染)
  - [预测与状态同步](#预测与状态同步)
  - [评测方法](#评测方法)
  - [复现](#复现)

## 性能

单机 Criterion 微基准（Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`）。200×60 屏幕的 VT 解析吞吐：

![bbb-term 终端解析各负载吞吐](https://x-0.kdns.fr/ERAnyL_rOVkRnOrk8yg-M2f461V94WPcdIP_6dHB46g)

表内单位 `MiB/s`，越大越好：

| 负载            |   吞吐 |
| --------------- | -----: |
| 重复 SGR        | 1039.1 |
| 纯 ASCII        |  700.3 |
| 混合 ANSI/UTF-8 |  673.0 |
| 滚动刷屏        |  507.5 |
| 纯 CJK          |  315.8 |
| CJK 混合        |  206.3 |

差异编码 19.7 µs，差异解码 30.4 µs，ANSI 渲染 27.5 µs，按键预测 44.2 ns。


## 使用与接口

```rust
//! 演示 `SspHost`、分片同步到 `SspClient`、屏幕差分与本地输入预测。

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

  // 客户端排队按键，并立即在本地画面层做自适应预测回显
  let seq = client.queue_key(b"a");
  pred.on_user_bytes(b"a", client.screen(), seq, start);

  // 远端 PTY 回显字符，打包 SSP 压缩状态分片
  let _reply = host.push_pty_bytes(b"a", start);
  let prev = Screen::new(80, 24);
  let frag_li = host.poll_frame_li(start + Duration::from_millis(20), 1200, true);
  assert!(!frag_li.is_empty());

  // 客户端重组状态分片，并收敛已确认的本地预测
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

  // 编码增量状态帧并在本地回放，再生成 ANSI 控制序列刷新终端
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

### 终端解析与屏幕网格

- `VtParser::feed`：扫描 ASCII 连续可打印段与 CSI / OSC / SGR / DECRQM / Kitty 键盘协议 / `DECSCUSR` 光标样式序列并更新 `Screen`；处理 DEC 制表符字符集、`IRM` 插入模式、自定义制表位、滚动区内的 `CUU`/`CUD` 边界夹紧，以及 `?5` 反显、`?1007` 交替滚屏、`?1048` 光标保存等模式。
- `Screen`：维护主备缓冲与滚动区域；每格 `Cell` 固定 8 字节，颜色存入按屏共享的 `StyleTable`，200×60 屏幕约 96 KiB。
- 字素簇：组合音标、`U+200D` 零宽连接、`U+FE0F` 变体选择符与区域旗帜在解析、差分量和 ANSI 渲染中保持完整，纯文本行不分配额外内存。

### 状态差异与终端序列渲染

- `encode_diff_to_vec` / `decode_apply_diff`：行级脏区与最小滚动提示的增量帧编解码。
- `render_ansi`：直接写入 `Vec<u8>`，仅输出最小游标定位、颜色切换、局部擦除与重复字符 `REP` 序列；`DECSCNM` 反显与 `?1007` 交替滚屏随模式变化同步到外层终端。

### 状态同步协议与输入预测

- `SspHost` / `SspClient`：提供 8 ms 合并窗口、按线速退让重传的帧分片、确认收敛与终端大小同步；`DEC 2026` 同步输出期间聚合整帧，丢帧后优先从已确认快照重发。
- `PredictionEngine`：支持 `Adaptive`、`Always`、`Never`、`Experimental` 四种模式。行内插入与退格会把光标后的文字整体右移或左移，宽字符与字素簇所在行退化为覆盖；新字符沿用左侧单元格样式，服务端确认后再传播真实样式。错配只作废该预测世代及更晚世代，密码框等无回显场景永不确认；确认前不关闭预测（滞回），长时间未确认时用下划线提示卡顿。`StatusBanner` 可渲染重连与弱网提示条。

## 性能评测明细

评测时间：2026-12-01；Apple M2 Max（12 核，64 GiB），macOS arm64，`rustc 1.102.0-nightly`。

### VT 解析

表内单位 `MiB/s`，越大越好；输入均为 200×60 屏幕的一帧。

| 负载                        |   吞吐 |
| --------------------------- | -----: |
| 重复 SGR                    | 1039.1 |
| 纯 ASCII                    |  700.3 |
| 混合 ANSI/UTF-8             |  673.0 |
| 滚动刷屏                    |  507.5 |
| 纯 CJK                      |  315.8 |
| CJK 混合                    |  206.3 |
| 混合 ANSI/UTF-8（持有快照） |  662.9 |

### 差异与渲染

表内单位 `µs`，越小越好。

| 操作                     |  均值 |
| ------------------------ | ----: |
| 差异编码                 | 19.67 |
| 差异编码（写入复用缓冲） | 19.90 |
| 差异往返                 | 51.40 |
| 差异解码                 | 30.39 |
| ANSI 渲染                | 27.46 |
| 单格差异编码             | 0.419 |
| 单格 ANSI 渲染           | 0.427 |
| 滚动差异编码             | 1.383 |
| 滚动 ANSI 渲染           | 1.202 |

### 预测与状态同步

表内预测单位 `ns`，其余单位 `µs`。

| 基准                   |  均值 |
| ---------------------- | ----: |
| 按键预测               |  44.2 |
| SSP 字典差异编码       | 47.91 |
| SSP 分片逆序重组 280 B | 88.01 |

### 评测方法

VT 解析对预生成的 200×60 帧重复喂入，覆盖纯 ASCII、CJK、SGR 与滚动刷屏；差异与渲染在完整屏幕与单格改写上分别测量；预测测量一次按键入队与本地回显；SSP 分片测量 40 帧压缩与 280 字节逆序重组。

### 复现

```sh
cargo bench -p bbb-term --bench term_hotpath
```


