# Issue 024: `~/.config/action` 全平台实机测试与 `skill/bench.md` 性能基准评测

状态：Todo
优先级：P0
依赖：`023`

## 任务清单

1. **接入多主机自动化测试矩阵**：
   - 将 `mpath-obfs`、`mpath-boot`、`uuh-term`、`uuh` 加入 `/home/winix/rs/net/mpath/action.js` 的 `test.pkg_li`。
   - 执行 `bun x rs.test -p mpath-obfs,mpath-boot,mpath-core,mpath-qio,mpath-ssh,uuh-term,uuh` 覆盖 `~/.config/action/test.js` 全部分发路由（`local` Arch x86_64、`m2` macOS arm64、`n1` Ubuntu arm64、`c1`/`c2`/`c3` NixOS x86_64、`sea`、`s1`、`6t` Android NixOS arm64 musl、`winyx` Windows x86_64、`warm` Windows arm64）。
   - 修复跨平台编译、链接、ConPTY、musl `termios`/`pts` 或 `AF_UNIX` 差异直至全主机通过。

2. **性能剖析与竞品基准评测（遵循 `skill/bench.md` 与 `skill/js.md`）**：
   - 新增 `uuh/bench/main.rs`（`[[bench]] name = "uuh_bench" harness = false`）输出结构化 JSON 与确定性 `parity` 指纹，评测：
     - `mpath-obfs` (`ihash`) vs `aes-gcm`（对标 Mosh 帧加解密）64B / 512B / 1400B 吞吐与延迟；
     - `uuh-term` VT 解析 + `FrameDiff` + `render_ansi` + `PredictionEngine` 吞吐与延迟；
     - `QioMpMux` 多会话共享端口包转发速率与 `uuh` 回环按键 RTT / 漫游切换延迟。
   - 新增 `uuh/bench/bench.js`（拆分 `hostConf.js`, `svgGen.js`, `mdGen.js`），调用 `benchRun` 在 `~/.config/action/bench.js` 全主机实机采集，支持 `--all`/`--local`/`--host`/`--render`/`--offline`/`--timeout` 与 `parityAssert`，通过 `@i18n.site/s3up/svg.js` 上传英文 SVG 图表并生成 `uuh/i18n/zh/bench/overview.md` 与 `detail.md`。
   - 运行 `perf` / profile 分析热路径瓶颈并完成针对性优化，再重跑基准与全量测试。

## 验收标准

- `~/.config/action` 下全部主机 `rs.test` 通过（无跳过或放松断言）。
- `rs.bench` 采集完成、`parity` 校验一致、`oxlint` 与 JS 检查零报错、`./sh/clippy.sh` 与 `./test.sh` 全绿。
