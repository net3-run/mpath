# 010 SSH 测试前后置清理固化与广域网基准（仅对标 `rsync`）

状态：Done（SSH 前后置清场固化完成，已在 5 节点 7 组真实公网链路完成仅对标 `rsync` 的基准采集与 SHA256 校验）

## 已完成部分

- `msync/bench/hostExec.js` / `clean.js` / `run.js` / `bench.js` / `pairBench.js`：固化前置清场 + `try/finally` 异常回收进程及 `/tmp/msync-bench-*` 并校验输出 `CLEAN_OK`，全仓移除与原版 `compio` 的基准对标路径。
  前置依赖：`005`, `006`, `007`, `008`, `009`

## 任务目标

1. **将测试前后置文件与进程清理固化进 SSH 测试/评测公共模块**（`msync/bench/hostExec.js` / `msync/bench/run.js` 及跨机打洞/多机 SSH 测试入口）：
   - 任何单机或双机远端用例/基准在 **启动前** 自动清杀残余测试进程并删除残留目录，**结束或超时 `finally` 块中** 强制回收进程并清场校验，不依赖外部单独执行 `clean.js`。
   - 为每台主机支持独立 `work_root`（`local` 使用 `/var/tmp/msync-bench` 规避 `/tmp` 配额限制，远端保持 `/tmp/msync-bench`），并探测接入 `c2`（`154.53.62.227`）。
2. **仅对标 `rsync` 执行实机多主机 WAN 基准（不再与原版 `compio` 对比）**：
   - 在前置依赖 **`014`** 与 **`008`** 合入并验证后，基于 `~/.config/action/host.js` 与 `msync/bench/server.nt` 调度可达真实主机组（`local`、`c1`、`c2`、`n1`、`sea`）与 `msync/bench/` 测试语料，实测 `msync` vs `rsync -a` / `rsync -az` 的耗时、线传输量、重传率。
   - 更新 `msync/bench/result.json`、`msync/i18n/zh/README.md` 与 `chart.svg`（仅经确认后发布 `i18n-site` 与 `bun x mdt`）。

## 实机公网评测结果摘要（`msync/bench/result.json`）

- 5 台节点前后置清理均验证 `CLEAN_OK`，所有传输报告 `ports_used=4` 且全量 SHA256 一致：
  - `local->sea`（ssh）：`.tar.xz` `3.454s (40.59 Mbps vs rsync-a 3.254s)`、`.tar` `1.001s (vs 4.521s / -az 0.838s)`、小文件 `1.012s (vs 4.042s / -az 0.904s)`、尾增量 `0.463s`、中增量 `0.352s`。
  - `c1->n1`（ssh）：`.tar.xz` `1.649s (119.71 Mbps vs 5.534s)`、`.tar` `1.284s`、小文件 `1.462s`、尾增量 `1.536s`、中增量 `1.008s`。
  - `c1->sea`（daemon）：`.tar.xz` `3.926s (40.58 Mbps vs 17.361s)`、`.tar` `6.092s`、小文件 `3.393s`、尾增量 `2.859s`、中增量 `1.777s`。
  - `c2->n1`（daemon）：`.tar.xz` `2.466s (85.72 Mbps vs 13.237s)`、`.tar` `1.570s`、小文件 `2.061s`、尾增量 `1.411s`、中增量 `1.325s`。
  - `c2->sea`（daemon）：`.tar.xz` `4.185s (39.09 Mbps vs 22.430s)`、`.tar` `4.360s`、小文件 `4.075s (vs >30s)`、尾增量 `2.654s`、中增量 `4.153s`。
  - `n1->sea`（daemon）：`.tar.xz` `4.879s (33.60 Mbps vs >30s)`、`.tar` `5.230s (vs >30s)`、小文件 `5.028s (vs >30s)`、尾增量 `3.745s`、中增量 `2.250s`。
  - `sea->n1`（daemon）：`.tar.xz` `3.354s (43.27 Mbps vs 6.266s)`、`.tar` `3.009s`、小文件 `2.921s`、尾增量 `1.673s`、中增量 `1.476s`。
- `--cc smooth` 验证：`local->sea` `3.255s`，`c1->n1` `1.642s`；`pull` `local<-sea` `1.030s`（`136.06 Mbps`）。
