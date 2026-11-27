# Issue 022: `bbb` 跨平台 PTY（Unix / Windows ConPTY）、本地 TTY 与本地守护 IPC

状态：Todo
优先级：P0
依赖：`020`, `021`

## 对标方案与设计

1. **新建 `bbb` crate**（`bin` + `lib`，使用 `rusty_alloc_api::RustyAlloc`、`clap_args`、`uuid`、`qio`、`ihash`、`log`/`log_init`）。
2. **跨平台 PTY（`src/pty/`）与一次性 Exec 子进程（`src/exec.rs`）**：
   - `PtySession`：`spawn`、`write`、`resize`、`recv_output` / `try_recv_output`、`try_wait_exit`、`terminate`。
   - `ExecSession`：支持 `ssh host cmd` 一行式非交互执行（独立 `Stdio::piped()` stdin/stdout/stderr 管道、EOF 传递、二进制透传与精确退出码，零 `Arc`/`Mutex`/`Atomic*`）。
   - `src/pty/unix.rs`（Linux glibc/musl + macOS）：`posix_openpt` + `grantpt` + `unlockpt` + `TIOCGPTN`/`TIOCPTYGNAME` 获取从设备路径 -> `fork` + `setsid` + `TIOCSCTTY` + `TIOCSWINSZ` + 环境变量初始化 + `execvp`；父端使用单一共享 `libc::poll` 线程复用全部活跃会话 PTY fd（零 per-session 线程膨胀，零 `Arc`/`Mutex`/`Atomic*`），经 `qio::chan` 与主 Reactor 通信。
   - `src/pty/win.rs`（Windows x86_64/aarch64）：`CreatePipe` + `CreatePseudoConsole` + `UpdateProcThreadAttribute(PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE)` + `CreateProcessW`（按 `pwsh.exe` -> `powershell.exe` -> `COMSPEC`/`cmd.exe` 选择默认 shell）+ `ResizePseudoConsole` + `ClosePseudoConsole`。
3. **本地 TTY 与尺寸监听（`src/tty.rs`）**：
   - 复用 `qio::tty::TtyDriver`（`tty_info`、`tty_set_raw` RAII guard），Windows 启用 `ENABLE_VIRTUAL_TERMINAL_PROCESSING` 并在 Drop 时恢复，退出自动复位终端状态。
   - 窗口尺寸变更：Unix 通过 `qio::signal` 监听 `SIGWINCH`，Windows 轮询控制台尺寸变化。
4. **每用户单守护 IPC 与无竞争选主（`src/ipc.rs`）**：
   - 固定每用户路径（Unix `$XDG_RUNTIME_DIR/bbb-<uid>.sock` 回退 `/tmp/bbb-<uid>/daemon.sock`；Windows `%LOCALAPPDATA%\bbb\daemon.sock`），支持 `--sock` 覆盖。
   - `std::fs::File::try_lock()` 锁定 `daemon.lock` 确保并发 SSH 登录只拉起唯一 `bbb --daemon`（Unix `setsid` + `/dev/null`；Windows `DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP` + `Stdio::null()`），防止 SSH 挂起。
   - 使用 `qio::uds` + `mpath-codec` 传输 `CreateSessionReq`/`Ack`、`PunchSignalRelay`、`BootstrapReady`。

## 正确性测试要求

- `bbb/tests/platform_base.rs`：实机 PTY 启动子命令采集输出、验证 `resize` 与精确退出码；并发 5 路 `ensure_daemon_connected` 竞态压测验证仅产生 1 个守护进程且全部成功握手。

## 验收标准

- `./sh/clippy.sh` 零警告、`./test.sh` 全量通过。
