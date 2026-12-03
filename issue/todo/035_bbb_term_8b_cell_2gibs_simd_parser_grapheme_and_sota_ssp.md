# Issue 035: `bbb-term` 8B `Cell`、2+ GiB/s SIMD 解析器、字素簇保真、无花屏极简 ANSI 与 SOTA SSP

状态：进行中（§1/§2/§4 完成；§3 结构与兼容完成，2 GiB/s 目标未达）
优先级：P0
依赖：无
正交修改范围：`bbb-term/`

## 竞品与学术论文对标

- 竞品：`../mosh`（`terminalframebuffer.h` / `terminaldisplay.cc:135-346` / `transportsender-impl.h:398-415` / `terminaloverlay.cc:96-795`）、Ghostty（8B `Cell` + `StyleTable` + SIMD/LUT VT 解析）、Alacritty `vte`（4 KiB 查表 DFA）、WezTerm/Kitty（稀疏 `grapheme_map`）。
- 规范与算法：Paul Williams VT500 4 KiB 状态迁移表 DFA、Unicode UAX #29 字素簇边界、ECMA-48 / xterm DEC 2026（Synchronized Output）、DEC Special Graphics。

## 问题剖析与 SOTA 优化方案

### 1. `[P0]` 五项立即造成花屏、撕裂、崩溃或密码泄露的正确性/安全 Bug

1. **Pending-Wrap 渲染花屏（`bbb-term/src/diff.rs:1757-1791`）**：上一行末列满格触发 `autowrap` 时设置 `wrap_ready_row = Some(r_idx - 1)` 并提前把逻辑 `cur_y = r_idx; cur_x = 0`，但真实终端仍停在 `(r_idx - 1, cols - 1)` pending-wrap。若第 `r_idx` 行第 0 列未变被跳过、第 5 列变化，输出 `\x1b[5C` (`CUF`) 会在上一行末空跑并把下一行内容画错行！修复：仅在实际写出 `(r_idx, 0)` 后才确认 `cur_y/cur_x`，若跳过首列则立即置 `cur_x = -1; cur_y = -1` 强制绝对 `CUP`（或对标 Mosh `terminaldisplay.cc:339-346` 强制重绘首列完成换行）。
2. **`DEC 2026 (SYNC_OUTPUT)` 被忽略引起 TUI 撕裂（`ssp.rs:418-525`）**：`VtParser` 已存 `term_mode::SYNC_OUTPUT`，`SspHost` 发送时却不检查导致 Neovim/Zellij/Claude Code 帧被拦腰截断；同时 `HDR_MODES` 每次开关白发模式头。修复：`SYNC_OUTPUT` 置位时 `sync_hold_since` 最多聚合 **120 ms**（`force_sync`/退出豁免）并从 wire `HDR_MODES` 掩码剔除该位。
3. **`FragAssembler` 单槽位多路径互毁与 32,000× 内存放大 DoS（`ssp.rs:543-614`）**：仅保留 1 个槽位，多路径下帧 `N+1` 早于帧 `N` 尾片到达即销毁帧 `N`；`MAX_FRAG_CNT = 16384` 让单包 12 B 伪造头直接分配 **384 KiB** (`vec![None; 16384]`)。修复：改为 **4 槽位乱序重组队列**，收紧 `MAX_FRAG_CNT = 512`（单帧上限 ~550 KiB）并懒分配分片 Vec；同步修复 `on_user_msg` 处理 `Resize` 漏置 `dirty_since`（`ssp.rs:340-347`）导致窗口缩放后死等不发帧的缺陷。
4. **密码框退格误确认 & `Delete/Home/End` 错位（`predict.rs:284, 431`）**：`predict.rs:431` `if pred.ch != pred.orig_ch || pred.blank` 导致无回显密码框按 Backspace 推进 `confirmed_epoch`，使后续密码字符在本地明文显示（违背 Mosh `CorrectNoCredit`）；`predict.rs:284` 忽略 `b'~' | b'u'` 使 `Delete/Home/End` 不进入 `tentative` 直接错位叠字。修复：删除 `|| pred.blank`；仅忽略鼠标 `M`/`m` 与焦点 `I`/`O`，`~`/`u` 强制 `become_tentative()`。
5. **4 处宽字符半格撕裂（`grid.rs:935-962, 1034-1069`、`cell.rs:292-300`）**：`erase_row_range`、`delete_chars`、`insert_chars`、`Row::resize` 在操作边界切断宽字符左/右半格时未清理残留半格。抽统一 `clear_wide_boundary` 清理。

### 2. `[P0]` Ghostty 8B `Cell` + `StyleTable` + `Row` 缓冲池与 UAX #29 字素簇保真

- **内存减半与零分配滚屏（`cell.rs:115-231`、`grid.rs:154-211`、`parser.rs:619, 1031`）**：
  - 将 16 B `Cell`（4 格/缓存行）重排为 **`#[repr(C, align(8))]` 8 字节**（8 格/缓存行）：`ch_flags: u32`（21b 码点 + `width:2b` + `wide_cont` + `has_grapheme` + `has_hyperlink` + `protected`）+ `style_id: u16` + `hyperlink_id: u16`；`StyleTable` 统一托管前景/背景/下划线色（解锁 `SGR 58/59` 与按格持久 `OSC 8` 超链接），200×60 屏体积从 **192 KiB 降至 96 KiB**。
  - `Row::fp_cache` 由 `(u64, bool)` 16B 改为 `StdCell<u64>` 8B（`0` 表示失效）；在 `Screen` 添加容量 8–16 的 `row_pool: Vec<Row>`，全屏 `scroll_up`/`scroll_down` 时通过 `Rc::try_unwrap` 回收滚出独占行并在 `row_mut` 优先复用，**将 4000 行连续滚屏的 3,940 次 3.2 KiB `malloc+memcpy` 降为 0 次堆分配**。
- **字素簇完整保真（`grid.rs:580, 857`、`diff.rs:796`）**：为 `Row` 增加 `extra: Option<Box<RowExtra>>`（内含 `grapheme_map: ihash::HashMap<u16, ...>`，纯 ASCII 时保持 `None` 零字节/零查询开销），支持零宽组合音标（`e\u{0301}`）、`U+200D` ZWJ Emoji 串（`👨‍👩‍👧‍👦`）、`U+FE0F` VS16 升宽、肤色修饰与成对国旗（`🇨🇳`）端到端解析、wire 同步与渲染（单格封顶 16 码点防 DoS）。
- **脏行位图与 $O(1)$ 增量比对**：`Screen` 维护 `gen_ctr` 与 `[u64; 4]` 脏行位图；`encode_diff_into` 与 `render_ansi` 前置 `Rc::ptr_eq(p, n)`（零指针解引用），仅改 1 行时 `encode + render` `< 2 µs`。

### 3. `[P0]` `VtParser` 546 MiB/s → 2.0–4.0+ GiB/s SIMD + LUT DFA 极速引擎与 VT500 补齐

- **消除 6 重性能瓶颈（`parser.rs:14-44, 115-508`、`grid.rs:479-662`）**：
  1. 在 `VtParser::feed` 入口一次性完成 `dispatch!(self.simd_level, ...)` 单态化，避免每片段重复分派；ASCII 扫描补齐 **`u8x16` + `u8x32`**（混合 ANSI 短片段 7–19 B 不再跳过 SIMD）。
  2. 基于 8B `Cell` 拆分 `put_ascii_run`（`has_sgr` 时去除内循环空格判断分支，用模板 `u64` SIMD 批量填充）。
  3. 重构 `put_utf8_run`：将 `row_mut(row_idx)` 外提到行循环外，行内直接索引写 `cell_li[col]` 并在换行/结束时一次性更新 `row.occ` 与 `mark_dirty`（消除每字符 3 次 `invalidate_fp` + `Rc::make_mut` 检查），且单遍吞吐中英混排空格与 UTF-8 避免乒乓切换。
  4. 为高频 SGR/CUP（`\x1b[0m` / `\x1b[m` / `38;2;r;g;bm` / `38;5;nm` / `CSI r;c H`）增加零参数数组直通快路径，其余控制序列迁至编译期 **4 KiB 查表 Paul Williams DFA**（取代 220 行手写嵌套 `match`）。
- **VT500/xterm 核心兼容补齐（`parser.rs:207, 254, 608, 731, 774`）**：实现 `ESC ( 0` / `ESC ( B` / `SO` / `SI` DEC Special Graphics 制表符、`CUU`/`CUD` 非 Origin 滚动区边界夹紧、`IRM` (`CSI 4 h/l`)、自定义 Tab Stop (`ESC H` / `CSI g`)、`?1048` / `?5` / `?1007`、`OSC 10/11` 背景色查询与 `env!("CARGO_PKG_VERSION")` `XTVERSION`。

### 4. `[P1]` 清理 `diff.rs` ~500 行死代码、Mosh 级极简 ANSI、`SspHost` 字典压缩与 Mosh 预测完善

- **删死代码 & 纠正基准**：彻底删除零生产调用的 `CellRun`/`RowPatch`/`FrameDiff`/`diff_screen`/`apply_diff` 等约 500 行旧 AST 代码；将 `diff.rs`（1912 L）拆分为 `diff/{mod,scroll,wire,ansi}.rs`；重构 `term_hotpath` 与 `bbb/bench/main.rs` 直接压测生产实跑的 `encode_diff_into` + `decode_apply_diff`。
- **极简 `render_ansi`**：增量模式继承 `prev.cursor`（省略逐字打字 6–10 B `CUP`）；补全 `CHA`/`VPA`/`CUB`/`CUD`/多 `\r\n`、`BCE` 非默认背景整行 `EL`/`ECH`、重复字符 `REP (CSI n b)`、无二次写入/无 `copy_within` 的算术对比 `push_sgr`（配合 `itoa` 消除手写十进制），以及无 `SYNC_OUTPUT` 终端移动前置隐身光标 `\x1b[?25l`。
- **SOTA SSP**：引入 Mosh `prospective_resend`（`diff_buf.len() < 1000` 时顺带比对 `ack_diff_buf` 加速丢包自愈）；全面复用 `decomp_buf`/`zstd_buf`/`user_msg_buf` 及单分片 12 B 包头预留切片；新增 16 KiB 静态/前缀终端 Zstd 字典（降低 `cat`/`ls`/`htop` 线缆流量 **30–50%**）；合并连续 Resize 风暴；`ack_timeout` 计入 `4 * rttvar + ACK_DELAY`。
- **`PredictionEngine` 对标 `mosh/terminaloverlay.cc`**：新增按行内插/退格右左移位、细粒度 `kill_epoch(bad_epoch)`（禁止错杀合法在途早期 epoch）、左侧单元格样式继承与确认后样式向下传播、`!active()` 滞回关闭防闪灭、大卡顿 `glitch` 下划线提示与宽字符末列换行补齐。
- **代码规范**：清理全 crate 复数命名（`cols`/`rows`/`bytes`/`delete_chars`/`is_blank_cells` 等）与 `diff.rs:1702`、`predict.rs:413,454` `.expect(...)`（移除 `immediate-abort` 下无谓 panic 路径）。

## 进度

### 已完成（§1 五项正确性/安全 Bug，均带回归测试）

1. **Pending-Wrap 渲染花屏**：`diff.rs` 现在只有“下一行第 0 列真的要写字符”时才复用 pending-wrap 假设；
   跳过首列 / 改中列 / `ECH` / 行尾 `EL` 一律把已知光标置为未知（`cur_x = -1; cur_y = -1`）后改发绝对 `CUP`。
   测试 `pending_wrap_second_row_repaint_is_not_offset`（修复前失败）。
2. **`DEC 2026` 撕裂**：`SspHost` 在 `SYNC_OUTPUT` 期间挂起已聚合帧，最长 `SYNC_OUTPUT_HOLD_MAX = 120 ms`
   （`force_sync` 与关闭 `?2026l` 立即放行）；`HDR_MODES` 走线剔除该位（`wire_mode()`）。
   测试 `sync_output_holds_frames_and_resize_marks_dirty`。
3. **`FragAssembler` 槽位互毁与放大 DoS**：改为 4 槽乱序重组（满槽时淘汰最旧帧），
   `MAX_FRAG_CNT = 512`，分片向量按已校验的 `frag_cnt` 懒分配；
   `UserEvent::Resize` 补 `dirty_since`（`on_user_msg(.., now)` 新增 `now` 参数）。
   测试 `fragment_reassembly_keeps_interleaved_frame`、`fragment_header_with_huge_count_is_rejected`、
   `sync_output_holds_frames_and_resize_marks_dirty`。
4. **密码框退格误确认 / 编辑键错位**：确认条件改为 `pred.ch != pred.orig_ch`（删除 `|| pred.blank`）；
   `~`/`u` 与其它未知 CSI 终结符统一 `become_tentative()`，仅鼠标 `M`/`m` 与焦点 `I`/`O` 忽略。
   新增只读 `PredictionEngine::confirmed_epoch()` 便于观测。
   测试 `blank_prediction_does_not_confirm_epoch`、`edit_keys_suspend_prediction_painting`。
5. **宽字符半格撕裂**：新增 `Row::repair_wide_pair()`，在 `erase_row_range`、`delete_chars`、
   `insert_chars`、`Row::resize` 后修复孤立的前导/续格。测试 `wide_glyph_boundaries_never_leave_half_cells`。

### 已完成（代码审查回合，子代理审查后修复）

- **帧末光标精确**：一帧可能在“写满最后一列”处结束，真实终端停在 pending-wrap，而下一帧继承的却是
  “已换行到 (0, r+1)” 的假位置（串行化错行）。现在帧末一律精确：未消费的 wrap 用 `forget_wrap()`
  统一丢弃信念（原先 5 段重复代码），`cursor_moved` 在位置未知时强制绝对 `CUP`；
  `cursor.wrap_pending` 分支删除（该位从不上线，属死代码）。新增 `wrapped_row_frame_ends_with_exact_cursor`。
- **sync output 三处收紧**：重传不再被 hold 拖延（重传不是新重绘）；一次超时后本回合不再 hold
  （修复“卡死的 `?2026h` 被永久压到 ~8fps”）；`next_flush_at` 返回 hold 窗口截止时刻，会话循环
  不再以 1ms 空转。
- **密码框**：cell 已 mismatch 时光标恰好对上也不再确认 epoch（回显机密）。
- **分片上限自洽**：`MAX_FRAG_CNT` 由 `MAX_PAYLOAD_BYTES / MIN_FRAG_BODY` 推导，合法大帧不再被拒。
- **编码失败不再静默**：`encode_buf_with`/`encode_diff_to_vec` 返回 `CodecResult`，失败时不发帧并保留
  `dirty_since` 等下一拍重试（原先会发出空 diff 导致客户端解不出帧）。
- **PTY**：slave 持有改为仅 BSD/macOS + `O_CLOEXEC`；持有期间退出 drain 读到空即止，不再白等 50ms。
- **本地 resize** 使 `prev_view` 失效，下一帧全量重绘，避免在途旧尺寸帧做增量写。
- **`repair_wide_pair`**：无宽字符行直接跳过（O(1) 快路径），修复后不再跳过下一格。
- **`mpath-ssh`**：`split_kv` 不再提前去掉引号，`Include "带空格 # 的路径"` 才不会被拆成三个模式
  （此前被静默忽略；这也是工作区测试门禁的红灯之一）。
- 测试加强：光标继承测试改为整屏回放比对；resize 测试补 `queue_key → queue_resize → queue_key` 与
  host 侧 `on_user_msg` 往返，验证两次按键各一次且只保留一个绝对尺寸。

### 已完成（§2 滚屏零分配 + §3 解析热路径第一批）

先用一次性探针把 `vt_parse` 拆成可控 workload（每类 4000 行、60 行屏）定位真实热点，
结论与直觉相反：**不是 SGR 解析，也不是滚屏平移本身**。

| workload  | 内容                         | 修复前                | 修复后                |
| --------- | ---------------------------- | --------------------- | --------------------- |
| 单字符行  | `a\r\n` ×4000                | 484 µs (121 ns/行)    | 236 µs (59 ns/行)     |
| 16 字符行 | `abcdefghijklmnop\r\n` ×4000 | 549 µs (137 ns/行)    | 318 µs (80 ns/行)     |
| 纯 `\r\n` | `\r\n` ×4000                 | 40 µs (10 ns/行)      | 40 µs                 |
| 仅 SGR(0) | `\x1b[0m` ×4000              | 43 µs (11 ns/序列)    | 43 µs                 |
| 纯 CJK    | `中文日志`×3 ×4000           | 788 µs (16.4 ns/汉字) | 697 µs (14.5 ns/汉字) |

1. **滚屏每行克隆 3.2 KiB 空行模板（真实主因）**：全屏 `scroll_up`/`scroll_down` 给新滚入行
   挂的是 `shared_blank_row` 的又一份 `Rc`，因此第一次写这一行时 `Rc::make_mut` 必须克隆整行
   （200 列 × 16 B）。现在两条全屏滚屏路径在覆盖前先 `Rc::try_unwrap` 回收“自己独占”的滚出行
   （`reset(Cell::BLANK, rev)` 清空、`occ = 0`、`wrapped = false`），直接把它当作新的空行；
   行尺寸不符或仍被他人共享时才回退到共享模板。稳态下滚屏不再有堆分配，也不再 memcpy 整行。
   测试 `scroll_recycles_rows_instead_of_cloning_blank_template`（检查每个可见行 `Rc::strong_count == 1`、
   回收行不带 `wrapped`、`\x1b[L` 反向滚屏同样回收；修复前失败）。
2. **宽字符一次写双格**：`Row::set_wide_pair` 取代两次 `set_cell`，`occ` 与 `invalidate_fp` 各只做一次
   （CJK 纯文本 −11%）。
3. **CJK 宽度快路径**：`wide_width_fast` 对 CJK 统一表意文字各区块直接返回宽度 2，绕开
   `unicode-width` 的范围二分（混合 workload −3~5%，其余字符仍走原表）。

**基准（criterion, release）**：`vt_parse/mixed_ansi_utf8_200x60` **860 → 667 µs（−24.3%，424 MiB/s）**；
`diff_encode` 20.9 µs、`diff_decode` 24.4 µs、`render_ansi` 21.3 µs 不变。
距 §2/§3 的 2 GiB/s 目标仍差 5 倍，剩下的大头是每字节成本本身（`put_ascii_run` 逐格 `Cell::new`、
每字符一次 `row_mut`、SGR 数字解析），需要 8 B `Cell` + 模板化批量填充 + LUT DFA 才能跨过。

### 已完成（审查回合：回收路径的正确性验证与基准补测）

子代理逐条核对了 `take_owned_li`/`width_bucket`/`set_wide_pair`，结论与实测：

- **正确性**：`scroll_up` 先取后转 head、`scroll_down` 先转 head 后取，两处槽位一致；`shift == 0/n`、
  非空 `fill`（带背景 `erase`）、行宽不符均正确回退；`[occ..]` 恒为 BLANK 的不变式成立（模糊测试通过）。
  `rows_equal_rc` **没有**“同 rev 即相等”快路径（rev 只喂 `changed_cnt >= 2` 启发式），
  所以回收行把 `rev` 置为当前 gen 不会误判两行相同。
- **宽度快路径**：对全部 `0..=0x10FFFF` 码点与 `unicode-width 0.2.3` 逐一对比，桶差异为 0。
- **测试加固**：测试开头钉住 `shared_blank_row(8)`，否则缓存被别的宽度替换后模板可能自身唯一，
  断言会空转通过；同时断言模板确实被共享。临时禁用回收后测试仍会在 `left: 3, right: 1` 处失败。
- **`ssp.rs` 在途快照不影响收益**（补测排除的疑问）：`SspHost::sent_li` 持有 `screen.clone()` 的浅拷贝，
  但那只让“快照时刻存在的行”计数 ≥ 2；一屏之内的输出就会把它们全部滚出，稳态回收照常生效。
  新增基准 `vt_parse/mixed_ansi_utf8_snapshot_held_200x60`（每次 `b.iter` 前持有一个 `screen.clone()`）：
  **672 µs，与无快照的 678 µs 持平**。
- **试过但撤回**：把 CSI 数字串改成“寄存器内整段累加、末尾写回”反而慢 5%（短数字串上双循环的
  分支预测代价更高），已回退，保持原逐字节实现。

### 已完成（§4 的清理与 ANSI/SSP 极简部分，已完成项）

- **删除死代码约 500 行**：`CellRun`/`RowPatch`/`FrameDiff`/`diff_screen`/`apply_diff` 及其专属辅助已移除
  （`diff.rs` 1912 → 1500 行）；测试、示例与两套 benchmark 改为压测生产实跑的
  `encode_diff_to_vec`（新增，复用缓冲）/`decode_apply_diff`，`bbb` bench 增加 `diff_apply_us` 指标。
  `bbb-term/src/bufencode.rs` 抽出共用的 grow-on-`BufferFull` 编码助手，SSP 与 diff 不再各写一份。
- **帧间光标继承**：增量帧从上一帧停靠的 `prev.cursor` 起算，打字时不再先付一次 `CUP`/`CUB`。
- **Resize 风暴合并**：拖拽窗口产生的连续 `SIGWINCH` 只保留最后一次绝对尺寸。

### 已完成（本轮：§2 收尾、§3 兼容与热路径、§4 部分）

- **8 字节 `Cell` + `StyleTable`**：`Cell { ch: char, attr: u16, style_id: u16 }`，编译期断言
  `size_of::<Cell>() == 8`；前景/背景/下划线色按屏 intern，200×60 屏幕由 192 KiB 降到 96 KiB。
  新增 `SGR 58/59` 下划线颜色，差分量与 ANSI 渲染都能往返；`Row::fp_cache` 改为 8 字节 `StdCell<u64>`。
- **UAX #29 字素簇端到端**：`Row::extra` 为纯文本行保持 `None`；组合音标、VS16 升宽、肤色修饰、
  `U+200D` ZWJ 家庭 Emoji、区域旗帜在解析、`encode_diff_into` / `decode_apply_diff`、`render_ansi`
  全链路保真，单格上限 16 码点。DCH/ICH/擦除/resize 同步搬移或清理簇映射。
- **VT500 补齐**：`ESC ( 0` / `ESC ) 0` / `SO` / `SI` DEC 制表符、`IRM` 插入模式、自定义制表位
  (`HTS` / `TBC` / `CHT` / `CBT`)、`?5`、`?1007`、`?1048`、ANSI `DECRQM`、`OSC 10/11` 查询，
  `XTVERSION` 改用 `CARGO_PKG_VERSION`。
- **解析热路径**：`find_non_printable_ascii` 增加 `u8x16` 回退；`try_fast_csi` 对 `SGR 0/m`、`EL 0`、
  `ED 2`、`CUP` 直接短路；带 SGR 的 ASCII 填充去掉逐字节空格判断。
- **ANSI 更省字节**：相同字形长串使用 `REP (CSI n b)`。**SSP**：新增 Mosh 式 prospective resend，
  当“已确认基线的差分”只比乐观差分大 256 B 以内时改用前者，单帧丢失不再等满 RTO。
- **滚屏真零分配**：`RowBuf` 的 `take_owned_li`（临时 `Vec` + `Rc::try_unwrap` + `Rc::new`）换成
  `recycle_slot`：滚出区域恰好就是滚屏后的空行槽位，直接在原槽位 `Rc::get_mut` + `reset`，
  不再分配 `Vec`/`Rc`，也不再搬运行。整屏与局部滚动（`IL`/`DL`）都走这条路径。
- 测试新增：8 B 断言与同风格共享 id、字素簇解析/差分/ANSI 往返、簇上限、DEC 制表符/SO-SI/IRM/
  制表位/DECRQM/XTVERSION/OSC 查询、`REP` 重放、丢帧后的 prospective 恢复（共 29 项全绿）。

**本轮实测（criterion `--quick`，主机 load average 33–43，并行编译 hio 使绝对值整体偏高，
仅同机同轮比较有意义）**：`pure_ascii_200x60` 340 → 288 µs、`pure_cjk_200x60` 795 → 609 µs、
`mixed_ansi_utf8_200x60` 973 → 843 µs（335 MiB/s）、持快照版本 972 → 716 µs、`diff_encode` 28.5 →
24.8 µs、`diff_decode` 38.0 → 33.0 µs；滚屏零分配前后分别为一轮 −13%~−26%。这些数字距 2 GiB/s
目标仍远，且受负载污染，不能作为验收依据。

### 已完成（VT500 兼容收尾：滚动区夹紧与模式上线）

- **`CUU`/`CUD` 非 Origin 夹紧**：新增 `Screen::row_floor` / `Screen::row_ceil`，按 xterm 语义，
  光标位于滚动区内（或下边界之上）时 `CSI A`/`CSI F` 停在 `scroll_top`、`CSI B`/`CSI E`/`CSI e`
  停在 `scroll_bottom`，与 `DECOM` 是否置位无关；光标在区外仍可走到屏幕首末行。
  测试 `cursor_movement_clamps_to_scroll_region_without_origin`。
- **`?1048` 可查询**：`DECRQM` 新增 `?1048` 报告（非持久模式，按 xterm 恒报 1）。
- **模式下发到外层终端**：`render_ansi` 的 `MODE_SYNC_LI` 增加 `?5`（`DECSCNM` 整屏反显）与
  `?1007`（交替滚屏），全量重绘与增量帧都随模式变化开/关，客户端不再只在本地记录。
  测试 `render_syncs_reverse_video_alt_scroll_and_decrqm_1048`。
- **自定义制表位回归**：补 `CHT (CSI I)` / `CBT (CSI Z)` 与 `HTS`/`TBC 0` 联合测试
  `cht_cbt_walk_custom_tab_stops`（默认停位、插停、删停、右边界停在末列、左边界停在 0 列）。

### 未完成（后续轮次已补齐，见 loop round 4/5/6）

- §3 的编译期 4 KiB Paul Williams DFA：round 4 已完成；2 GiB/s 目标尚未达成（round 6 有新的
  结构优化与实测，见下）。
- §4 的 16 KiB 静态 Zstd 字典：round 4 已完成（`fdict.rs`，`ZstdDict` / `ZstdDictIntro`）。
- §4 的预测器行内插、`kill_epoch`、左侧样式继承与滞回关闭：round 6 已完成。

### 附带修复

- **PTY 末尾输出丢失（真实缺陷，非测试问题）**：BSD/macOS 在最后一个 slave 关闭时会丢弃 master 上
  排队的数据，与 pidfd reaper 竞争，导致 `cmd; exit` 只拿到退出码、输出为空
  （`pty_spawn_resize_output_and_exit_code` 在并发负载下约 1/3 概率失败）。现在会话期间持有
  一个 slave fd，连续 6 轮全量测试 0 失败。
- 预测/渲染门槛复查：`kbd_flags` 只在“全部按键转义”（bit 3）时禁用预测（fish 的 `CSI = 5 u` 不再静默关闭预测）；
  `--predict` 默认改为 `always`；`push_sgr` 不再产生裸 `ESC[m`（tmux 状态栏下划线清除后丢前景/背景色）。

## 正确性与性能验收

- **正确性测试**：
  1. Pending-wrap 下一行首列不变、中列改写回放逐格一致测试。
  2. `e\u{0301}`、`👨‍👩‍👧‍👦`、`⚠️`、`🇨🇳` 经 `VtParser -> encode_diff_into -> decode_apply_diff -> render_ansi` 端到端完整保真测试；纯 ASCII `Row::extra == None` 断言。
  3. 多路径乱序双帧交替到达 `FragAssembler` 重组测试、12 B 恶意高 `frag_cnt` 零放大测试、`SYNC_OUTPUT` 120 ms 原子帧聚合测试、`Resize` 合并与即时触发测试。
  4. 密码框退格不确认 epoch 测试、`Delete`/`Home`/`End` 进入 tentative 测试、行内插入移位与 `kill_epoch` 测试；`DEC Line Drawing`、`CUU`/`CUD` 滚动区、`erase_row_range`/`DCH`/`ICH`/`resize` 宽字符防撕裂测试。
- **性能基准**：
  - 编译/运行期断言：`size_of::<Cell>() == 8`，4000 行滚动解析总分配次数 **`< 70`**（原 ~4000）。
  - `term_hotpath`: `vt_parse/mixed_ansi_utf8_200x60` 从 `516 µs (546 MiB/s)` 降至 **`< 140 µs (> 2.0 GiB/s)`**，新增 `vt_parse/pure_ascii_200x60` **`> 4.0 GiB/s`**；`render_ansi_200x60` **`< 8 µs`** 且 `vim`/`htop` 输出 ANSI 字节 **`-25% ~ -45%`**；仅改 1 行时 `encode_diff_into + render_ansi < 2 µs`；SSP 启用终端字典下 `ls`/`htop` 线缆字节 **`-30%+`**。

## 代码规范与工程门禁

- 严格遵守 `clippy.toml` 与 `./skill/rust.md`（使用 `itoa`/`ihash`/`fearless_simd`/`memchr`），拆分超过 600 行文件，0 警告通过 `./sh/clippy.sh`、`./test.sh`、`cargo shear`。

## 本轮进展（2026-11-28）

- 8 字节 `Cell` 与按屏 `StyleTable`，200×60 屏幕 192 KiB 降到 96 KiB；支持 `SGR 58/59` 下划线颜色。
- UAX #29 字素簇在解析、差分与 ANSI 渲染全链路保真，纯文本行不额外分配。
- DEC 制表符/`IRM`/制表位/`?5`/`?1007`/`?1048`/`DECRQM`/`OSC 10/11`/真实版本 `XTVERSION`。
- 滚屏改为原地 `recycle_slot`，去掉临时 `Vec`、`Rc::try_unwrap` 与 `Rc::new`；`REP` 压缩重复字形，SSP 增加 Mosh 式 prospective resend。
- 29/29 测试通过。剩余：4 KiB 编译期 DFA 与 2 GiB/s 目标、Zstd 字典、预测器行内插与命名清理。
- 复核修复：VS16 升宽与 `IRM` 插入后调用 `repair_wide_pair`，`TBC 3` 清空制表位后 `resize` 不再重建默认值，行指纹对 `gr_map` 迭代顺序不敏感，解码列宽与解析端统一使用 `width_bucket`。

### 渲染残影专项（2026-11-28）

- **末列宽字符换行**：原实现把光标所在末列直接清空。若该列是已有宽字符的续格，会留下孤立宽头，渲染成半字残影；tmux/xterm 的真实行为是保留末列内容并换行。现仅置 `wrapped` 与脏标记，不清内容。
- **ICH/DCH 半格修复顺序**：`Row::repair_wide_pair` 的早退只扫描 `[..occ]`，而右移会把宽头移出旧 `occ`，随后 `occ = cols` 才暴露孤立宽头。现先把 `occ` 扩到整行再修复。
- **非全屏滚动区下溢**：`top = 0` 且 `shift > bottom` 时 `bottom - shift` 下溢（debug panic，release 巨大循环）。现仅在 `shift <= bottom` 时拷贝。
- **验证**：`render_ansi` 回放差分 fuzz（40×10/80×24/23×7/132×40/100×30，数千种子）与 tmux 3.8 真实终端对拍全部一致；新增回归测试 `wide_wrap_at_last_column_keeps_previous_content`、`scroll_up_region_anchored_at_top_full_shift`。

**与 mosh 的差异**：mosh 的 `Cell` 用单个 `wide` 位加 `get_width() == 2`，续列只是间隔格，`put_row` 按宽度跨过，因此模型里不存在可被孤立的续格，擦除也永远不会从半格开始；bbb 为 8 B/cell 的紧凑布局显式存 `WIDE` + `WIDE_CONT` 两格，必须在每条边界编辑路径维护配对不变量。mosh 还会按 terminfo 的 `ech`/`bce` 能力保守降级，bbb 目前无条件使用 `REP`/`ECH`；在缺少这些扩展的终端上也可能出现旧字残留，属于后续可选加固。

### 客户端日志污染终端（2026-11-28）

- `log_init` 默认使用 stdout appender，而客户端 stdout 正是渲染字节流。用户环境常设 `RUST_LOG=debug`，漫游/重连日志会直接插进正在绘制的提示符，把内容顶起、留下残行，表现为“光标比最后一行高一行”的偶发残留。
- 现在除 `--daemon` 外的模式统一 `set_max_level(LevelFilter::Off)`（与 `--serve-session` 原有逻辑一致）；daemon 的 stdio 已重定向到 `/dev/null`。
- 用 `tmux pipe-pane` 抓取 Tide/fish 原始输出，分别回放到 tmux 与 `VtParser`，逐格与光标一致，确认解析与差分本身没有偏移。

### clear 后高 CPU 自旋与 Tide 瞬时提示符残留（2026-11-28）

- **现象**：连按几次 Enter 再执行 `clear`，客户端与远端 daemon 同时长时间占满 CPU（实测 10+ 分钟），画面停在旧提示符且不再响应；`--predict` 开关无关。
- **根因**：`tide_prompt_transient_enabled=true` 时 Tide 每次执行命令都会重绘 `❯` 瞬时提示符，`clear` 前后的屏幕差分包含大量重复 prompt 行。`autozstd::Adaptive` 依据 `NetSignal::low_latency` 可能为这类重复 diff 选择较高的 mzstd 级别；mzstd 的 lazy/bt match finder 在该输入上退化到分钟级 CPU，帧发不出去，客户端与 daemon 都卡在压缩/解压路径（`sample` 栈落在 `mzstd` 的 `bt_find_best_match` / `compress_block_mls`）。
- **修复**：SSP 屏幕帧固定使用 `Level::Fastest`（线性压缩），不再让自适应选择高等级；`bw_bps` 参数保留给调用方但不再参与屏幕帧压缩。修复后同一慢速序列 CPU 降到约 1%，会话不再卡死。
- **残留画面**：Tide 的瞬时提示符可能在 `clear` 后把旧 prompt 画回旧行（远端屏幕本身如此；plain ssh 因时序不同常看不到）。禁用 `set -U tide_prompt_transient_enabled false` 后 bbb 屏幕干净，属于 fish/Tide 环境行为，不是 bbb 的解析或差分错误。
- **验证**：新增 `ssp_diff_roundtrip_fuzz`（5000 例）、`ssp_diff_roundtrip_after_clear`、`ssp_diff_roundtrip_slow_clear_residue`、`ssp_dense_clear_frame_applies_exactly`、`vt_parser_clear_split_across_feeds`；`bbb` + `bbb-term` 共 60/60 测试通过。

### SSP 前瞻重传与零分配帧路径专项（2026-11-28，`feat/r2-bbb`）

- **Mosh 式 `prospective_resend` 收紧**：仅当乐观差分 `< 1000 B` 时才补算 acked 基线差分，选择条件改为
  `ack <= optimistic || (ack < 1000 && ack < optimistic + 100)`；大帧不再白付一次差分编码。
- **帧路径复用缓冲**：`autozstd::encode_into` 写入常驻 `zstd_buf`；`frag_buf` 一次分配装下整帧所有分片，
  12 B 分片头就地写入，分片 `Bytes` 用 `split_to().freeze()` 零拷贝切出，尾部保留 4 KiB 余量，
  连续小帧不再分配；`user_msg_buf` 用 `BytesMut` 切分复用，且直接遍历 `pending_li` 编码，
  不再为每条消息克隆 `event_li`。新增 `SspHost::poll_frame_into`，daemon 复用同一个
  `Vec<Bytes>` 并 `drain` 发送，帧列表也不再逐帧分配。`decomp_buf` 常驻接收解压结果
  （`autozstd` 暂无 decode-into API）。
- **ACK 超时**：新增 RFC 6298 风格 RTT 方差 EWMA，`ack_timeout = 4 * rttvar + ACK_DELAY (25 ms)`，
  夹在 40–1000 ms；抖动大的链路不再被固定超时误重传。
- **Resize 风暴**：客户端已合并待发 Resize；`SspHost::on_user_msg` 现在也把一批内连续 Resize 合并为
  一条 `UserAction::Resize`，PTY 只收一次 ioctl，键击会中断合并、保持顺序。
- **测试**：新增 `prospective_preferred`/`ack_timeout`/`rttvar`/分片头就地写/分片分配复用/user-msg 复用/
  帧列表复用 7 个单元测试，以及 `prospective_resend_heals_lost_frame_without_rto`、
  `host_merges_consecutive_resize_actions` 2 个集成测试；`bbb-term` + `bbb` 86/86 通过。
- **基准（`term_hotpath --quick`，同机）**：`diff_encode` 19.9 µs、`diff_decode` 30.9 µs、
  `render_ansi` 26.5 µs、`mixed_ansi_utf8` 659 µs（428 MiB/s），较上一轮持平或略优。

## loop round 2（子代理 r2-bbb，2026-11-28）

- **Mosh 式预期重传**：仅对 `<1000 B` 的预测帧做 prospective resend，`ack_timeout = 4×rttvar + ACK_DELAY`，高抖动链路不再被固定超时误重传。
- **缓冲复用**：zstd/frag/user_msg 缓冲与帧列表复用，resize 风暴在客户端与 `SspHost` 双侧合并，PTY 只收一次 ioctl 且键击保持顺序。
- 测试：新增 7 个单元测试 + `prospective_resend_heals_lost_frame_without_rto`、`host_merges_consecutive_resize_actions`；`bbb-term`+`bbb` 86/86。
- 剩余：链路层批量发送与渲染脏格差分（下一轮 r3-bbb）。

## loop round 3（子代理 r3-bbb，2026-11-28）

- **链路层批量写**：新增 `bbb/src/batch.rs`，`flush_batch` 用栈上 `[IoSlice; 16]` 按 MTU（64 KiB）合并 `writev`，只消费真实写入字节并保持顺序与 drain/flush 语义，不跨 tick 缓冲；接入 pty 键击、子进程 stdin 与 daemon 单 datagram 的连续 `Input`（Resize 前强制 flush 保序）。插桩测试：10×100 B @MTU 400 → 3 次写；单帧 → 1 次写且空 flush 0 次；`WouldBlock` 保留余量不丢不重不乱序。
- **渲染脏行/脏格差分**：用测试锁定已有跳过逻辑：整屏/DECSTBM 滚动不再重打移动行，IL/DL 只重绘暴露行，仅属性变化只重编一格，相同屏幕输出空 ANSI；新增 `diff_encode_one_cell` 0.42 µs、`render_ansi_one_cell` 0.41 µs、scroll 1.34/1.14 µs 基准。
- 测试：`bbb-term`+`bbb` 96/96（并行即可，e2e 无需串行）。
- 剩余：§3 的 4 KiB DFA / 2 GiB/s 解析器重写与 Zstd 字典（未在本次范围）。

## loop round 4（子代理 r4-bbb，2026-11-28，`feat/r4-bbb`）

- **编译期 4.5 KiB DFA**：`parser.rs` 用 `const fn build_dfa()` 生成 `[state × byte] → (next_state, action)` 的 Paul Williams 全状态表（Ground/Escape/EscapeIntermediate/CSI Entry·Param·Intermediate·Ignore/OSC/DCS，共 9 态 × 256 字节 = 4608 B），控制字节不再走嵌套 `match` 级联；动作（打印、C0、清序列、CSI 入口、OSC/DCS 批量扫描、参数累积、私有前缀、终结字节）由一张 26 项动作表分派。
- **CSI 快扫器**：新增 `CSI_CLASS` 类表 + `fast_csi`，一次连续扫描 `ESC [ 参数 中间 终结`，参数直接累加，遇到 C0/ESC/DEL/高位字节把状态交回 DFA 继续（`\x1b[2\nC` 之类语义与旧实现逐字节一致）。
- **单态化 SIMD**：`feed` 入口一次 `dispatch!` 进入 `feed_simd`，可打印串扫描不再每片段重复分派；`find_non_printable_ascii` 改为泛型 `S: Simd`，按长度选标量/u8x16/u8x32。
- **CRLF 后重新扫描**：换行结束一行后直接回到可打印串扫描，不再把下一行首字节单独送进 DFA。
- **网格热路径**：`StyleTable::intern` 单条 memo（纯文本行不再为同一 rendition 反复哈希）、滚动路径不再每行构造共享空行句柄（`recycle_slot` 仅在需要时取模板）、`put_ascii_run` 默认 rendition 分支改为常量 `attr/style_id` 填充（可向量化为每 4 格一次宽存储）、`occ` 由逐字节比较改为一次 `rposition`、`put_utf8_run` 让宽表意文字跳过 `is_extend_candidate` 扫描并外提 INSERT 判定。
- **每会话 Zstd 字典**：新增 `bbb-term/src/fdict.rs`（`DictEncoder`/`DictDecoder`），主机从前 8 个 ≥96 B 差分帧（≤16 KiB）训练 raw-content 字典，用下一帧实测（字典帧必须比普通 zstd 小 8% 以上）才启用；随后在 SSP 流内一次性公告 `[u32 长度][字典][字典压缩差分]`。帧布局零改动：既有 1 字节压缩标签扩展出 `ZstdDict(2)` / `ZstdDictIntro(3)`，`PROTO_VER` 升到 5 在 bootstrap 阶段拦截版本错配。字典帧只用于「客户端已确认公告、且基线 ≥ 公告帧号」的差分；公告未被确认时逐帧重发；回退到更旧基线（`old_num != last_sent_num`）时重新公告；无法解开的字典帧按「缺基线」丢弃而不是报错中断会话。
- **基准（`term_hotpath --quick`，同机同轮，load ~10）**：`pure_ascii_200x60` 244 → 97 µs（700 MiB/s，−60%）；纯 ASCII 连续流（无 CRLF）23.8 µs = **2.56 GiB/s**；`pure_cjk` 543 → 446 µs（222 MiB/s，−17%）；`mixed_ansi_utf8` 657 → ~615 µs（460 MiB/s，−7%）；`diff_encode` 19.2 µs、`diff_decode` 30.3 µs、`render_ansi` 27.1 µs 持平。新增 `ssp_dict` 基准：TUI 重绘流 40 帧 3434 B → 2901 B（**−15.5%**，32 帧用上字典），公告一次性成本 ~5.6 KiB 摊到长会话。
- 说明：18 B「16 可打印 + CRLF」夹具受每行一次整屏滚动（~10 ns）与 16 格存储（~2.6 ns）限制，实测下限 ~20 ns/行；2 GiB/s 目标在连续纯 ASCII 流上达成，行式夹具停在 ~700 MiB/s。
- 测试：`bbb-term`+`bbb` 102/102。新增 `escape_stream_is_chunking_invariant`（整块 vs 逐字节喂入的渲染等价）、`c0_inside_csi_params_executes_and_resumes`、`private_marker_after_params_is_ignored`、`osc_aborted_by_escape_keeps_following_sequence`、`ssp_session_dictionary_roundtrips_and_shrinks_frames`、`ssp_dictionary_survives_lost_announcement`。
- 剩余：`put_utf8_run` 每字符仍重复取行（`Rc::make_mut`）与边界检查，宽字符路径 13.6 ns/字符；混排基准的 SGR 序列仍占 ~40 ns/行；字典公告可考虑一次性控制通道以省掉重复公告。

## loop round 5（子代理 r5-bbb，2026-11-28）

- **`put_utf8_run`**：同一行连续 run 只借一次行（`set_cell`/`set_wide_pair` 直写、`mark_dirty` 合并到末尾），cluster、插入模式、宽字符换行前回退到光标路径；新增 CJK 重载基准与「run vs 逐字符等价」测试。
- **重复 SGR 快路径**：缓存上一次完整 SGR 字节与前后 rendition，命中只需 memcmp 且要求前态一致；不同/畸形序列走原解析。新增 `repeated_sgr` 242.4 µs（834 MiB/s）与 `cjk_mixed` 1.525 ms 基准。
- **字典公告收敛**：`ZstdDictIntro` 每会话只发一次并跟踪其帧号；确认窗口过期则回退到已确认基线重新公告。`PROTO_VER` 5 与「无法解开的字典帧按缺基线丢弃」语义不变。
- **基准（`--quick`，同机）**：`pure_cjk` 464.4 → 402.6 µs（−13.3%）、`mixed_ansi_utf8` 696.5 → 483.7 µs（−30.6%，584 MiB/s）、`mixed_snapshot` 643.0 → 500.7 µs（−22.1%）、`pure_ascii` 104.3 → 100.6 µs（−3.6%）。
- 测试：`bbb-term`+`bbb` 105/105。注：首版 `repeated_sgr_cache_preserves_renditions` 自身写错（循环复用固定期望值），已改为每次重置后比较首次应用状态，并补 `58:2:…`（下划线色）、`4:3`（下划线样式）缓存命中与 `…254`/`…255`、`38;5;20`/`38;5;200` 前缀反例。
- 遗留：对端始终不确认时仍依赖链龄回退；混排解析 584 MiB/s，未达 2 GiB/s 目标。

## loop round 6（子代理 r6-bbb，2026-11-29，`feat/r6-bbb-term`）

### 模块拆分（全部生产源码 < 600 行，`#[allow]` 归零）

- `parser.rs`（1805）→ `parser/{mod,scan,state,dfa,fast,exec,csi}.rs`：DFA 状态/动作与 4.5 KiB 表、
  SIMD 可打印扫描、CSI 快扫、C0/ESC/OSC 执行、CSI/SGR 分发各自成模块。
- `diff.rs`（1716）→ `diff/{mod,scroll,encode,decode,ansi,render}.rs`：滚动检测、行/格编码、
  解码应用、ANSI 参数拼装、`render_ansi` 分离；公共导出不变。
- `grid.rs`（1448）→ `grid/{mod,rowbuf,write,edit,scroll,charset,tab}.rs`：`Screen` 字段留在
  `grid` 根模块，写、编辑、滚动、字符集、制表位各自 `impl` 子模块。
- `ssp.rs`（1330）→ `ssp/{mod,user,frame,frag,host,client}.rs`；`predict.rs`（646）→
  `predict/{mod,state,input,cull,render}.rs`。
- 复数命名：`Row::is_blank_cells` → `is_blank_row`，`delete_chars`/`insert_chars`/`erase_chars`
  → `*_char_run`，`put_utf8_run` 内 `chars` → `char_iter`。`Screen::cols/rows` 是 `bbb` 直接读取的
  公共字段（`bbb/bench/main.rs:62`、`bbb/src/client.rs:1266`），按要求保持不动。

### `PredictionEngine` 对标 Mosh `terminaloverlay.cc`

- **行内插入/退格移位**：新字符落在行中非空文本之前时，把光标后的可编辑尾段整体右移一列；
  行内退格把尾段左移并擦除原末列。尾段只接受单列普通字形：宽字符头/续格、字素簇一律放弃移位
  （退化为覆盖），避免切断半个宽字或丢失组合音标；遇到连续两格空白即视为右侧提示符的
  间隔而停止，不会把右对齐 prompt 一起推动；尾段碰到行尾也不移位。
- **细粒度 `kill_epoch(bad_epoch)`**：tentative 世代错配时只丢弃 `epoch >= bad_epoch` 的格预测与
  光标预测，已确认世代内容不被清空；随后把光标预测重新锚定到宿主真实位置并把
  `prediction_epoch` 前移一位。只有已确认内容的错配或光标错位才整屏 `reset()`。
  同一列被后续编辑重新描述时，旧预测在入队时会替换掉（否则 `cull` 会读到过期错配）。
- **密码框零信用不变式**：`pred.ch != pred.orig_ch` 才记信用；空白预测、与宿主原字符相同的
  预测都只算 `CorrectNoCredit`。宽字符预测额外校验续格仍配对。
- **左侧样式继承与确认后传播**：新字符/移位字符继承左格（光标在 0 列时用当前 SGR 在本屏
  `StyleTable` 中查找）的 `style_id` 与属性位；某个预测被确认后，把宿主真实样式传播给同行
  更右侧仍在途的预测。
- **滞回与卡顿提示**：SRTT 降到阈值以下时，只要还有未确认预测就保持预测开启；预测等待
  ≥250 ms 触发显示并累计 `glitch_trigger`，≥5 s 直接置为 `2 × GLITCH_REPAIR_CNT` 并打开下划线；
  快速确认按 150 ms 间隔逐个偿还信用。

### 解析热路径

- **`put_utf8_run` 直写**：行内不再逐字调用 `set_cell`/`set_wide_pair`（每次 `clear_gr` +
  `invalidate_fp`），改为直接写 `cell_li`，`occ` 与 `mark_dirty`（含指纹失效）整段只做一次；
  只有存在 `extra` 时才逐格清字素位。CJK 连续文本每字符成本下降。
- **CSI 前置判定**：Ground 循环在 SIMD 可打印扫描前先识别 `ESC [`，省掉每个颜色/模式序列前
  一次必然返回 0 的向量扫描。
- **默认 rendition 直通**：`StyleTable::intern(Style::default())` 直接返回 id 0，不再为每行
  `SGR 0` 后的一次普通文本（以及滚动空白填充）做哈希查找。`StyleTable::find` 供预测器只读
  继承光标样式。
- **实测（criterion `--quick`，同机 load ≈ 11，绝对值仅同轮可比）**：
  `mixed_ansi_utf8_200x60` 417–424 µs（**665–677 MiB/s**，round 5 为 483.7 µs / 584 MiB/s）、
  `mixed_ansi_utf8_snapshot_held` 423.4 µs、`pure_ascii` 99.6 µs（690 MiB/s）、
  `pure_cjk` 321.1 µs（309 MiB/s，round 5 为 402.6 µs）、`repeated_sgr` 198.1 µs（1.02 GiB/s）、
  `predict/on_user_key` 40.7 ns；帧侧 `diff_encode` 19.9 µs、`diff_decode` 30.4 µs、
  `render_ansi` 27.6 µs、`encode+render` 单格各约 0.42 µs，与上一轮持平。
- **2 GiB/s 仍未达成**：行式夹具每行只有 ~83 B，却要付出 3 次 ASCII 段调用、1 次 UTF-8 调用、
  2 个 SGR、一次整屏滚动与一次新行；剩余成本是这些固定开销，而不是逐字节扫描。曾尝试把
  ASCII 与 UTF-8 合并成一次 run，结果 ASCII 走 `put_utf8_run` 的逐字符路径反而慢约 40%，已回退。
- **审查复核**：`put_utf8_run` 在整段结束后统一 `trim_occ()`（覆盖「宽字符头被覆盖、续格恰为
  `occ-1`」时旧 `set_cell` 会即时裁剪的语义，补 `中`→`x` 后 `occ == 1` 的断言）；预测器三处重复的
  `RENDITION_MASK` 收敛到 `predict/state.rs`；行内移位的同列预测一次 `retain` 批量替换，避免
  逐格 O(n) 扫描；`diff/render.rs` 的 `prev.expect(...)` 改为 `map_or`。
- **软除法门禁**：worktree 没有 `sh/` 符号链接，直接对 `cargo bench -p bbb-term --no-run`
  产出的 `term_hotpath` 二进制运行 `sh/profile_softdiv.py`，`bbb_term` 内 `__udivti3`/`__divti3`
  引用数为 **0**。

### 测试

- `bbb-term/src/` 已无任何 `#[cfg(test)]`：原 `ssp.rs` 的 7 个内部单测迁到
  `tests/ssp.rs`（分片头/计数、跨帧缓冲复用、心跳 buffer 复用、输出 `Vec` 复用、ACK 定时器方差
  与上下限、心跳 ACK 水位），全部走公共 API。
- 新增 `tests/predict.rs` 6 项：行内插入右移、行内退格左移、宽字符/字素簇不移位、`kill_epoch`
  隔离、密码框永不确认（含「预测字符等于宿主原字符」零信用）、Ghostty+Tide 连续 Enter
  无幽灵空行。
- 全量：`bbb-term` + `bbb` **110/110**；`cargo clippy -p bbb-term -p bbb --tests --all-targets
-- -D warnings -W clippy::absolute_paths` 零告警；`escape_stream_is_chunking_invariant`、
  `render_ansi_roundtrip_fuzz_with_full_width_prompts`、`rapid_enter_ghostty_osc133_freshline_and_osc_cup_sync`、
  `ssp_sync_preserves_wrap_pending_alt_resize_and_il_col` 均通过。

## loop round 7（2026-11-29，`feat/r7-core-term-perf`）

- **`put_utf8_run` 宽字符批处理**：新增 `put_wide_ideograph_run` 快速路径，按“行”借一次 `row`，用 `char_indices` 每标量只解码一次、直接写 `(WIDE, WIDE_CONT)` 两格；插入模式、`wrap_pending`、ZWJ 前导与混合尾部一律回退 `put_utf8_generic_run`，自动换行语义（满行 pending-wrap、末列宽字先换行、非自动换行跳过）与通用路径逐格一致。`utf8_run_matches_scalar_writes_on_wide_and_ascii` 及 81 项 `bbb-term` 测试全绿。
- **实测（criterion `--quick`，同机；先 `git stash` 取基线）**：`pure_cjk_200x60` 326.8 → 301.3 µs、`cjk_mixed` 1265 → 1129 µs、`scroll_flood_4000_lines` 325.1 → 310.7 µs、`mixed_ansi_utf8` 413.2 → 412.2 µs；但同期 `pure_ascii` 控制项也由 108.0 → 97.7 µs（机器漂移约 9%），归一化后 CJK 收益落在噪声内。根因是通用路径在 r6 已把 `row_mut` 提到行循环外，宽字符本就不逐字取行；本轮收益来自去掉逐标量 `width_bucket`/簇检查与重复 UTF-8 解码，保留该路径以固定“一行一次借用”的结构。
- **基准补齐**：`term_hotpath` 新增 `scroll_flood_4000_lines_200x60`（4000 行唯一内容，压 COW/行回收）、`diff_encode_into_200x60`（生产 `encode_diff_into` + 调用方 `Writer`）、`diff_roundtrip_200x60`（`encode_diff_to_vec` + `decode_apply_diff`）、`ssp_frag/reassembly_reversed_280b`（280 B 分片倒序重组，99–101 µs，23 MiB/s）。
