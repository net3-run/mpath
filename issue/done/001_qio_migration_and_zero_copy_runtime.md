# 001 `compio` / `crossfire` 全量迁移至 `qio` 与零拷贝运行时

状态：Done（提交 `3e1868a`）

## 完成内容

- 删除 `mpath-compio`，引入 `mpath-qio`，全工作区运行时、UDP/TCP/UDS 网络、文件 I/O、定时与 CPU 拓扑绑核统一迁移至 `/home/winix/rs/io/qio`。
- 使用 `qio::chan`、`qio::sync`、`qio::topo`、`qio::uds` 替换 `crossfire` 与 `core_affinity`。
- 在 `qio` 侧补齐缺失兼容原语（提交 `ca3b855`）。
- 完成 `msync` 对比 `rsync` 的初始公网 WAN 评测并更新中文文档。
