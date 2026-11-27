# Issue 029: `bbb-term` COW 行共享、$O(R)$ 滚屏区间渲染、SSP 乐观流水线与 `qio` 异步 PTY

状态：Todo
优先级：P0
依赖：`026`

## 竞品与论文对标

- 竞品：`../mosh`（`src/terminal/{terminalframebuffer.h,terminaldisplay.cc,terminaloverlay.cc}`、`src/network/transportsender-impl.h`）、Ghostty（8B `Cell` + `StyleTable`）、Alacritty `vte`（4 KiB 查表 DFA + `Row::occ` 水位）。

## 复杂度分析与优化清单

1. **COW `Rc<Row>` 网格、懒分配备用屏与 8B `Cell` 架构（$O(RC) \to O(R)$ 指针快照）**
   - **现状**：`Screen` 急切分配 `primary_li` + `alt_li` 两套独立行向量（`200×60` = 120 次堆分配 / 384 KiB）；Host 发送历史 32 帧全深拷贝最高 12.7 MiB/会话；Client 每帧 3 次深拷贝（~1.15 MiB）。
   - **目标**：参考 Mosh `shared_ptr<Row>` 改为 `Rc<Row>` 写时复制 + 全局共享单例空白行 + `alt_li: Option<Vec<Rc<Row>>>` 懒初始化；引入环形行游标实现全屏 $O(1)$ 滚屏；`Row` 维护有效列水位 `occ: u16` 将清空/编码从 $O(C)$ 降至 $O(\text{occ})$；中长期对齐 Ghostty 探索 8B `Cell`（`codepoint + style_id: u16` + 侧表 Grapheme Cluster 修复 ZWJ/变音符丢失与 `SGR 58`）。

2. **$O(R)$ 指纹直方图滚屏检出与 `DECSTBM` 局部滚动（消除空白屏 $O(R^2 C)$ 悬崖）**
   - **现状**：当屏幕底部大部分为空白行时，Issue `026` 增加的 64 位指纹在空白行上全碰撞，导致 `detect_scroll_up` 退化回 $O(R^2 C)$ 重复扫描；每次 `diff_screen` 与 `render_ansi` 重复计算指纹；缺失下滚（`CSI T` / `ESC M`）与 `DECSTBM` 状态栏局部滚动区渲染；`diff_screen` 构造 `Vec<RowPatch>`/`Vec<CellRun>`/`String` 中间 AST 触发千次堆分配；`apply_diff` 按整行重分配 `Vec<Cell>`；`render_ansi` 缺失 `\r`/`\b`/`\x1b[H`/`CUF`/`ECH` 优化与增量 SGR 重置。
   - **目标**：在 `Row` 上懒缓存 `(fp: u64, is_blank: bool)`；采用非空行哈希表 + 偏移量投票直方图实现 **$O(R)$ 同时检出上滚、下滚与 `DECSTBM` 局部区间**；将 `diff_screen` 改为零分配直接流式序列化 `encode_diff_into`；优化线协议位图 + varint（单格变更降低 4–6× 字节）；按 Mosh 实现最小 ANSI 差异渲染并保留行末自动换行连续性。

3. **SSP 协议修复静默花屏与乐观状态流水线**
   - **现状**：`SspClient::on_wire_fragment` 缺少 `old_num` 时直接将 diff 应用到空白屏导致静默花屏；`SspHost` 仅相对 `acked_num` 生成 diff，在高 RTT 下造成 $O(F^2)$ 带宽放大；固定 `COALESCE_DELAY=8ms` / `RESEND_INTERVAL=100ms` 无视 SRTT；`FragAssembler` 仅单槽位且 95% 单分片仍走多次分配/拷贝；`encode_buf_with` 每帧清零 8 KiB（可复用 `mpath_codec::Writer::from_uninit`）。
   - **目标**：参考 Mosh `TransportSender` 实现 `assumed_receiver_state` + `throwaway_num` + `clamp(SRTT/2, 20ms, 250ms)` 自适应步调；缺基准帧时丢弃并等待主机退回受保护的 `acked_num`；单分片 `frag_cnt == 1` 零拷贝直通。

4. **SIMD `VtParser`、状态机修复与有界稀疏 `PredictionEngine`**
   - **现状**：`VtParser::feed` 在 `Ground`/`OSC` 使用标量循环、`UTF-8` 做三遍扫描；存在 `\x1b[1;m` 尾随分号未推入默认 `0` 及 `DcsIgnore` 未重置 `osc_esc` 的 Bug；`exec_osc` `mem::take` 丢弃复用容量；`PredictionEngine` 用 `VecDeque::retain`（$O(K)$）且无界增长（$O(K^2)$）、未记录 `original_contents` 致密码框潜在误确认、退格宽字符只清 1 列。
   - **目标**：利用 `fearless_simd` / `memchr` 加速 `Ground` 与 `OSC`/`DCS` 扫描（目标 >1–3 GiB/s）；修复尾随分号与 `DcsIgnore` Bug；`PredictionEngine` 改为 $O(1)$ `pop_front` + 有界按行稀疏覆盖层并补齐宽字符与原字符校验。

5. **`bbb` 运行时异步化与 `qio` 原语统一（消除共享线程阻塞与 2.6s 客户端冻结）**
   - **现状**：`pty/unix.rs` 在全局共享 `bbb-pty-poll` 线程中同步 `thread::sleep`/`waitpid` 阻塞全机所有会话，空闲 250ms 唤醒，`slot_li` $O(S)$ 扫描，write 路径 4 次拷贝；`exec.rs` 每会话起 4 个 OS 线程 + 无界 `std::sync::mpsc`；`client.rs` 将 `roam.poll_recovery`（2.6s）阻塞在主事件循环、每帧立刻发纯 ACK、缺失 `SIGTERM`/`SIGHUP`/`SIGCONT` 恢复；`daemon.rs` 100ms 空轮询且无限 `try_recv` 可饿死其他会话；`client.rs` 与 `daemon.rs` 重复定义存在 >4 KiB 静默截断 Bug 的 `encode_codec`。
   - **目标**：迁移 `pty/unix.rs`、`exec.rs`、`client.rs` stdin 到 `qio::proc` + `qio::watch::{wait_raw_fd, wait_proc_exit}`；`poll_recovery` 异步 `spawn_local` 非阻塞；接入 `qio::signal` 实现异常退出 TTY 还原与 `SIGCONT` 重绘；清理 `uuid`、`daemon.rs`/`client.rs` 死字段与重复编解码函数，改用 `mpath_codec::{encode_to_vec, decode_exact}`。

## 正确性与性能验收

- **正确性测试**：`SspClient` 缺基准帧丢弃不花屏测试、`\x1b[1;m` 解析等价测试、宽字符预测退格/密码框覆盖测试、`pty` 子进程卡死 D 态隔离测试。
- **性能基准**：`bbb_bench` 全屏空白行 diff、高滚屏输出、VT 解析吞吐、4 路复用意向及按键端到端延迟对比。
