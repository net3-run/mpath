# 010 SSH 测试前后置清理固化与广域网基准（仅对标 `rsync`）

状态：In Progress（SSH 前后置清理固化与 `rsync` 独占对标脚本已完成；待在 `~/.config/action/host.js` 真实节点组运行压测并采集数据）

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
