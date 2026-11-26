# 010 SSH 测试前后置清理固化与广域网基准（仅对标 `rsync`）

状态：Todo（P1）
前置依赖：`005`, `006`, `007`, `008`, `009`

## 任务目标

1. **将测试前后置文件与进程清理固化进 SSH 测试/评测公共模块**（`msync/bench/hostExec.js` / `msync/bench/run.js` 及跨机打洞/多机 SSH 测试入口）：
   - 任何单机或双机远端用例/基准在 **启动前** 自动清杀残余测试进程并删除残留目录，**结束或超时 `finally` 块中** 强制回收进程并清场校验，不依赖外部单独执行 `clean.js`。
2. **仅对标 `rsync` 执行实机多主机 WAN 基准（不再与原版 `compio` 对比）**：
   - 基于 `~/.config/action/host.js` 调度可达真实主机组与 `msync/bench/` 5 场景测试语料（不可压缩 `.tar.xz`、可压缩 `.tar`、1904 小文件、尾部增量 +64 KiB、中间增量 +64 KiB + 高延迟高丢包大文件/百万小文件/目录恢复场景），实测 `msync`（含新 VectorCDC/`ihash`、亚毫秒 Pacing、Aspera 风格 CC）vs `rsync -a` / `rsync -az` 的耗时、线传输量、重传率与两端 CPU 占用。
   - 核实并更新 `msync/i18n/zh/README.md` 与 `chart.svg`（仅经确认后发布 `i18n-site` 与 `bun x mdt`）。
