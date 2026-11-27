# Issue 018: `~/.config/action` 多主机交叉编译调度与 `msync/bench` `bench.md` 规范改造

状态：Todo
优先级：P0

## 任务清单

1. **优化 `~/.config/action/{host,build,bench,test}.js` 与新增 `mpath/action.js`**
   - 为高速构建机（`local` 32 核 `/var/tmp`、`n1` `aarch64-linux-musl-gcc`、`c1`/`c3` 8 核）合理映射 `x86_64` 与 `aarch64` 构建任务。
   - 将弱算力/纯运行节点（`6t` `aarch64` 手机、`s1`、`sea`）设为 `build: false` + 显式 `target`，由快节点交叉编译后分发执行。
   - 在仓库根新建 `action.js` 配置 `msync` 默认 `test` 与 `bench` 参数。
2. **按 `skill/bench.md` / `skill/js.md` / `skill/doc.md` 重构 `msync/bench/`**
   - 安装 `@i18n.site/s3up`；移除修改 `README.md` 锚点的 `readmeSync.js`，改为 `mdGen.js` 独立生成 `msync/i18n/zh/bench/overview.md` 与 `msync/i18n/zh/bench/detail.md`，并在 `msync/i18n/zh/README.md` 使用 `${ ./bench/overview.md }` 与 `${ ./bench/detail.md }` 递归包含。
   - 在 `server.nt` 接入可达全量节点（含交叉编译分发的 `6t`、`s1`、`sea` 与 `c1`/`c2`/`c3`/`n1`/`local`），支持 `--all` / `--local` / `--host` / `--build` / `--render` / `--offline` / `--timeout` 与 SHA256 一致性校验、SVG 上传与前后置 `CLEAN_OK`。
   - 同步修正 `mpath-core/i18n/zh/README.md`、`mpath-link/i18n/zh/README.md`、`i18n/zh/README.md` 中过时接口描述。

## 验收标准

- `bun check msync/bench/*.js` 零报错。
- 完成本机交叉编译（含 `6t` `aarch64-unknown-linux-musl`）并跑通多主机 `msync` vs `rsync` 实测与文档渲染（暂停于人工审阅，确认后再 `i18n-site` 与 `bun x mdt`）。
