# Issue 026: 热路径剖面优化、`bbb-term` 滚动渲染与并发 SSH/STUN 启动

状态：Done
优先级：P0
依赖：`025`

## 问题与对标分析

1. **竞品与论文对标（`../mosh/src/terminal/`、SSP 状态同步）**
   - Mosh `Display::new_frame`（`terminaldisplay.cc`）在检测到屏幕向上滚屏时直接输出 `\x1b[r` + 定位底行 + `\n` 触发终端硬件滚动，仅重绘新露出的底部少数几行；而 `bbb-term/src/diff.rs` 目前的 `render_ansi` 对整屏变化逐行全量重绘。
   - `bbb-term/src/diff.rs::detect_scroll_up` 直接逐像素比对整行 `Row::cell_li`，未缓存行指纹时为 $O(R^2 C)$；`encode_row_runs` 对每个文本段先空配 `String::new()`；`SspHost::poll_frame_li_with_net` 每帧重新分配 `raw_diff` / `encoded` 堆向量。
   - `bbb-term/src/parser.rs::VtParser::feed` 仅对纯 ASCII（`0x20..0x7F`）做批量写入，遇到 UTF-8 多字节文本（中文日志/终端输出）与紧凑 CSI 序列时退化为逐字节分发与逐字查行锁步更新。

2. **共享端口与首包建联热路径（`mpath-punch` / `mpath-qio` / `mpath-boot` / `bbb` / `msync`）**
   - `MuxInner::handle_inbound_udp` 与 `PunchPacket::decode_verify` 对所有数据包先算 CRC32 再检魔数；`spawn_mux_tasks` 64 连抽排循环内每包重复 `Instant::now()`；`drive_all` 先拷贝全量 `sid` 到 `sid_buf` 再逐个二次哈希查找 `entry_map`。
   - `bbb::boot_ssh_bbb_conn` 与 `msync::bootstrap_client_over_ctl` 先串行执行 SSH 连接与通道握手（消耗一个完整广域网 RTT），再阻塞等待 `prepare_dual_stack_punch`（450 ms STUN/公网探测），本可与 SSH 握手完全并发重叠。

## 优化与测试计划

1. **UDP 复用零开销入口与 `drive_all` 单次借用遍历**
   - `PunchPacket::decode_verify` 先校验长度、`PUNCH_MAGIC`、`PUNCH_VERSION` 再算 CRC32；`handle_inbound_udp` 增加 `plain.len() == PUNCH_PKT_LEN` 快速守卫。
   - `spawn_mux_tasks` 每次 RX 突发复用单次 `Instant::now()`；`MuxInner::drive_all` 直接 `entry_map.borrow_mut().iter_mut()` 原地驱动并移除冗余 `sid_buf`。
2. **`bbb-term` UTF-8 / CSI 批处理、指纹滚屏检出、滚动序列渲染与 SSP 复用**
   - `Screen::put_utf8_run(&mut self, text: &str)` 整段写入连续 UTF-8（含 CJK 宽字符与自动换行边界）；`VtParser::feed` 新增 `Ground` 态 UTF-8 整块直通、`\r\n`/`\n` 批处理及完整 CSI 内联快路径。
   - `detect_scroll_up` 增加 64 位行指纹预筛选；`encode_row_runs` 预扫描切片容量；`render_ansi` 复用 Mosh 风格全屏滚屏输出并将滚动窗口对应行作为对比基线。
   - `SspHost` 复用 `diff_buf` / `frame_buf`。
   - 补齐 `bbb-term/tests/term.rs` 单测，校验 UTF-8 分片边界、CSI 快路径与滚屏渲染后回放与逐字节解析逐格等价。
3. **SSH 控制面与双栈 STUN 并发建联**
   - `mpath-boot/src/pool.rs` 新增 `inject_peer_hint_into_prepared` 供 SSH 获悉 `peer_ip` 后零开销注入路径提示（含 loopback 快路径），并在 `mpath-boot/tests/boot.rs` 添加单元测试。
   - `bbb/src/client.rs` 与 `msync/src/bootstrap.rs` 在发出 SSH 建联/握手前并发启动 `prepare_dual_stack_punch`。

## 实测结果（AFTER vs BEFORE）

- `detect_scroll_up` 预哈希方案在 `bbb_bench` 实测中导致 `diff_us`（`22.45 -> 48.70 us`）与 `render_ansi_us` 退化（整行扫描无法在首列失配时短路），已按实测结果回退为短路切片比对并保留 `row_has_non_blank` 守卫与 Mosh 风格全屏滚动序列。
- `local`（AMD RYZEN AI MAX+ 395）`vt_parse`：`794.09 us`（`355.48 MiB/s`）提升至 `603.3 us`（`467.9 MiB/s`，`+31.6%`）；`n1`（Linux ARM64）提升至 `166.9 MiB/s`（`+32.2%`）；新增 `m2`（macOS Apple M2 Max）实机通过 7 crate `rs.test` 并完成 9 机 `bbb_bench` 全员 `parity` 校验与发布部署。

## 验收标准

- `./sh/clippy.sh` 零警告、`./test.sh` 全量通过、`cargo shear --color never` 无冗余依赖。
- `bbb_bench`（本地 + `bbb/bench/bench.js` 多机采集）呈现可量化提速且 `parity` 校验一致，更新 `bbb` 多主机实机部署。
