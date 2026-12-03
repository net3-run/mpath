# Issue 020: `bbb-term` Sans-I/O 终端状态机、SSP 状态同步与自适应输入预测

状态：Todo
优先级：P0
依赖：`019`

## 对标方案与设计

参考 `../mosh/src/terminal/`、`../mosh/src/statesync/` 与 `../mosh/src/frontend/terminaloverlay.{h,cc}`，以纯 Sans-I/O 单遍确定性有限状态机实现 `bbb-term`：

1. **紧凑内存布局与缓存友好数据结构（`src/cell.rs`, `src/grid.rs`）**：
   - `Cell` 打包 `ch: char`、`fg: u32`、`bg: u32`、`attr: u16`、`width: u8`（编译期 `assert!(size_of::<Cell>() <= 16)`，每缓存行容纳 4 个单元格）。
   - `Row` 携带单调递增 `gen: u64` 与 `wrapped: bool`，diff 时按 `gen` O(1) 跳过未变更行。
   - `Screen` 维护主屏/备屏双缓冲、光标状态、保存光标、滚动区 `scroll_top..=scroll_bottom`、窗口标题与 `TermMode`（origin/autowrap/cursor_visible/alt_screen/app_cursor/app_keypad/bracketed_paste/mouse_mode/focus_event）。

2. **Paul Williams VT500 单遍 DFA 解析器（`src/parser.rs`）**：
   - 支持增量 UTF-8 解码与 C0/ESC/CSI/OSC 状态转移（零正则、零回溯），覆盖光标移动、擦除、行/字符增删、滚动区 `DECSTBM`、SGR 16/256/24-bit RGB、备屏 `?47/?1047/?1049`、鼠标 `?1000/?1002/?1003/?1006`、括号粘贴 `?2004`、`DSR 6n` 响应、OSC `0/2` 标题与 `52` 剪贴板透传。

3. **增量状态同步与最小 ANSI 渲染（`src/diff.rs`, `src/ssp.rs`）**：
   - `diff_screen` 检测整屏上下滚动提示 `ScrollHint` 并对变更行做 RLE 压缩；`render_ansi` 生成面向真实终端的极简 ANSI 差分字节流（增量 SGR、最小光标跳转、行尾 `EL`）。
   - `HostFrame` / `UserMsg` 通过 `mpath-codec` 编解码与 `autozstd` 自适应压缩；支持大屏差分分片重组，收到更新 `new_num` 立即丢弃未齐旧分片，实现零队头阻塞。
   - `SspHost` 实现 `8 ms` 合帧窗口、历史快照裁剪（上限 32 帧）与基于确认号的快速增量重传；`SspClient` 合并连续按键与窗口缩放事件。

4. **自适应输入预测与断网浮层（`src/predict.rs`）**：
   - 对齐 `../mosh/src/frontend/terminaloverlay.{h,cc}`：`PredictMode::{Adaptive, Always, Never, Experimental}`、`prediction_epoch`/`confirmed_epoch` 门控、可打印字符/Backspace/Delete/方向键预测、SRTT/Glitch 阈值触发与瞬态下划线标记、密码输入无回显自动回滚与抑制、备屏默认暂停。
   - `StatusOverlay` 在断网或重连时无损叠加右上/顶部状态栏，恢复通讯后自动还原真实单元格。

## 正确性测试要求

- VT 解析器矩阵测试（CJK 宽字符、24-bit 真彩、滚动区、备屏切换、`DSR 6n`）。
- 性质测试：任意初始/目标屏幕满足 `apply_diff(A, diff(A, B)) == B`，且 `render_ansi` 重放至干净终端后单元格一致。
- SSP 分片丢包/乱序收敛测试与 `PredictionEngine` 确认、下划线清除、密码回滚测试。

## 性能基准设计

- `bbb-term/benches/term_hotpath.rs`（`harness = false`）：测量 10 MB 混合 ANSI/UTF-8 终端输出解析吞吐（MB/s）、200×60 屏 `diff_screen + render_ansi` 延迟（µs/frame）及 `PredictionEngine` 单键开销（ns/key）。

## 验收标准

- `./sh/clippy.sh` 零警告、`./test.sh` 全量通过。
