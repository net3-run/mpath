# Issue 029: `bbb-term` COW 行共享、$O(R)$ 滚屏区间渲染、SSP 乐观流水线与 `hio` 异步 PTY

状态：Done
优先级：P0
依赖：`026`

## 竞品与论文对标

- 竞品：`../mosh`（`src/terminal/{terminalframebuffer.h,terminaldisplay.cc,terminaloverlay.cc}`、`src/network/transportsender-impl.h`）、Ghostty（8B `Cell` + `StyleTable`）、Alacritty `vte`（4 KiB 查表 DFA + `Row::occ` 水位）。

## 复杂度分析与优化清单

1. **COW `Rc<Row>` 网格与懒分配备用屏（$O(RC) \to O(R)$ 指针快照）**
   - **现状**：`Screen` 急切分配 `primary_li` + `alt_li` 两套独立行向量（`200×60` = 120 次堆分配 / 384 KiB）；Host 发送历史 32 帧全深拷贝最高 12.7 MiB/会话；Client 每帧 3 次深拷贝（~1.15 MiB）。
   - **目标**：参考 Mosh `shared_ptr<Row>` 改为 `Rc<Row>` 写时复制 + 线程局部共享空白行 + `alt_buf: Option<RowBuf>` 懒初始化；引入环形行游标 `RowBuf { row_li, head }` 实现全屏 $O(1)$ 滚屏；`Row` 维护有效列水位 `occ: u16` 与 `fp_cache`，将清空/比对/编码从 $O(C)$ 降至 $O(\text{occ})$。

2. **$O(R)$ 指纹直方图滚屏检出与 `DECSTBM` 局部滚动（消除空白屏 $O(R^2 C)$ 悬崖）**
   - **现状**：当屏幕底部大部分为空白行时，64 位指纹在空白行上全碰撞，导致 `detect_scroll_up` 退化回 $O(R^2 C)$ 重复扫描；缺少下滚（`CSI T` / `ESC M`）与 `DECSTBM` 状态栏局部滚动区渲染；`diff_screen` 构造中间 AST、`apply_diff` 整行重分配、`render_ansi` 缺少增量 SGR/CUF/ECH/autowrap 连续性。
   - **目标**：在 `Row` 上懒缓存 `(fp: u64, is_blank: bool)`；采用非空行哈希表 + 偏移量投票直方图实现 **$O(R)$ 同时检出上滚、下滚与 `DECSTBM` 局部区间**；新增零分配直接流式编解码 `encode_diff_into` / `decode_apply_diff`；按 Mosh 实现最小 ANSI 差异渲染（含 `\r`/`\x08`/`\r\n`/`DECSTBM`/`ECH`/多比特下划线样式增量 SGR 重置）。

3. **SSP 协议修复静默花屏与乐观状态流水线**
   - **现状**：`SspClient::on_wire_fragment` 缺少 `old_num` 时直接将 diff 应用到空白屏导致静默花屏；`SspHost` 仅相对 `acked_num` 生成 diff；固定步调无视 SRTT；`FragAssembler` 单分片仍走多次分配拷贝且误丢缺基线重传帧；`encode_buf_with` 每帧清零 8 KiB。
   - **目标**：参考 Mosh `TransportSender` 实现 `pick_assumed_base` + `throwaway_num` + `send_interval(rtt_us)` / `ack_timeout(rtt_us)` 自适应步调；缺基准帧时丢弃并等待主机退回受保护的 `acked_num`；单分片 `frag_cnt == 1` 零拷贝直通并通过 `has_synced`/`applied_num` 避免误判回退重传；复用 `Writer::from_uninit` 与 `encode_to_vec`。

4. **SIMD `VtParser`、状态机修复与有界稀疏 `PredictionEngine`**
   - **现状**：`VtParser::feed` 在 `Ground`/`OSC` 使用标量循环；存在 `\x1b[1;m` 尾随分号未推入默认 `0` 及 `DcsIgnore` 未重置 `osc_esc` 的 Bug；`exec_osc` `mem::take` 丢弃容量；`PredictionEngine` `retain` 为 $O(K)$ 且无界、未校验 `orig_ch` 致密码框潜在误确认、退格宽字符只清 1 列。
   - **目标**：利用 `fearless_simd`（`u8x32`）与 `memchr2` 加速 `Ground`/`OscString`/`DcsIgnore` 扫描并优化 UTF-8 单遍快路径；修复尾随分号与 `DcsIgnore` `\x1b\x07` Bug；`PredictionEngine` 改为有界 `pop_front` + `orig_ch` + `backspace_width` 校验及 `prediction_epoch` 抑制。

5. **`bbb` 运行时异步化与 `hio` 原语统一（消除共享线程阻塞与客户端冻结）**
   - **现状**：`pty/unix.rs` 在共享 OS 线程 `bbb-pty-poll` 中同步 `thread::sleep`/`waitpid` 阻塞全机所有会话；`exec.rs` 每会话起 4 个 OS 线程 + 无界 `std::sync::mpsc`；`client.rs` 将 `roam.poll_recovery`（2.6s）阻塞在主事件循环、每帧立刻发纯 ACK、缺失 `SIGTERM`/`SIGHUP`/`SIGCONT` 恢复且使用 `uuid`/`hio_trait` 及有 >4 KiB 截断风险的 `encode_codec`；`daemon.rs` 空闲 100ms 轮询、无界 `try_recv` 饥饿风险。
   - **目标**：`/home/winix/rs/io/hio` 新增 `SignalKind::Continue` (`SIGCONT`) 并在 `hio::signal` 重导出 `SignalDriver`/`SignalKind`/`SignalSet`；迁移 `bbb/src/pty/unix.rs`、`bbb/src/exec.rs`、`bbb/src/client.rs` stdin 至 `hio::watch::{wait_raw_fd, wait_proc_exit}` 与 `hio::proc`；异步 `spawn_local` 非阻塞重连、25ms/4-frame 延迟 ACK、`SIGTERM`/`SIGHUP`/`SIGCONT` 还原与重绘；删除 `uuid`/`hio_trait`/`DirectClientOpt::port_cnt`/重复 `encode_codec`；修复 `daemon.rs` `find_daemon_pid` `cmd_is_daemon` 误匹配 `--daemon-idle` 自杀缺陷并精确化超时与 `MAX_PTY_DRAIN_BATCH = 16`。

## 实现与验收记录

1. **Wave C1：`bbb-term` COT 网格、$O(R)$ 滚屏、SSP 流水线与 SIMD 解析器**
   - 修改 `bbb-term/src/{cell,grid,lib,diff,ssp,parser,predict}.rs` 与 `bbb-term/Cargo.toml`（引入 `ihash`/`memchr`/`fearless_simd`）。
   - 新增单测：`ssp_client_drops_diff_when_base_missing_without_garble`、`vt_parser_trailing_semicolon_sgr_and_dcs_ignore_osc_esc`、`predict_wide_char_backspace_and_password_box_original_contents`、`scroll_histogram_up_down_decstbm_and_blank_screen_roundtrip`。

2. **Wave C2：`hio` 信号扩展与 `bbb` 全异步运行时重构**
   - 修改 `/home/winix/rs/io/hio/{hio_trait,hio_posix,hio_mac,hio}/src/signal.rs` 与 `hio_trait/tests/ext_contract.rs`（`cargo test -p hio_trait -p hio_posix -p hio_signal -p hio_linux -p hio --all-features` 全部通过）。
   - 重构 `bbb/src/{pty/unix.rs,exec.rs,tty.rs,client.rs,daemon.rs,cli.rs,lib.rs,ipc.rs}` 与 `bbb/Cargo.toml`；在 `bbb/tests/platform_base.rs` 新增卡死子进程隔离测试 `pty_stuck_child_does_not_block_sibling_session_or_terminate`（验证 `< 100ms` 非阻塞退出与兄弟会话 `< 1s` 完成）。

3. **实测与基准（最终验证后）**
   - `cargo +nightly fmt --all && ./sh/clippy.sh`：**0 warnings / 0 errors**。
   - `./test.sh`：**288 passed, 2 skipped (0 failed, 5.087s)**。
   - `cargo bench -p bbb-term --bench term_hotpath -- --quick`:
     - `vt_parse/mixed_ansi_utf8_200x60`: `516.32 µs` (`546.73 MiB/s`)
     - `diff_and_render/diff_200x60`: `15.538 µs`
     - `diff_and_render/render_ansi_200x60`: `15.640 µs`
     - `predict/on_user_key`: `5.3333 ns`
   - `cargo bench -p bbb --bench bbb_bench -- --quick`（Linux x86_64）：
     - `term: vt_parse=508.03 us (555.7 MiB/s) diff=14.94 us render_ansi=15.50 us predict=5.3 ns`
     - `mux: 4sess=144.22 Kpps (6.93 us/pkt) rtt_p50=7.46 us rtt_p95=9.30 us roam=50.22 us`
